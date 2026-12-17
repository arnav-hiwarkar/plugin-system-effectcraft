mod art;
mod clone_keys;
mod cues;
mod delivery;
mod duplicate;
mod filter;
pub use filter::FilterApply;
mod flow;
mod guides;
mod lighting;
pub use cues::{BeatEdit, BeatOptions, BeatSpeed, CueKind, VerifiedCue};
mod mix;
mod particles;
pub use particles::ParticleMotion;
pub mod picture;
mod reveal;
mod shake;
mod surface;
mod tile;
pub use surface::Surface;
pub use surface::saved;
mod wipe;
use super::{LayerTarget, PreviewTask, preview};
use crate::Session;
use craft_plugin_review::{
    field::{bodies, rig},
    library::Host,
    tool::{Command, Ticket, ToolGrant, ToolOffer},
};
use effectcraft_project::{AutoOrient, ItemKind, Keyframe, Layer, LayerSource, Project, Value};
use effectcraft_time::Tick;
pub use wipe::VerifiedWipe;

#[derive(Clone)]
pub struct Scene {
    offer: ToolOffer,
    surface: Option<surface::Plan>,
    target: LayerTarget,
    vertices: Vec<crate::VertexRef>,
    cue: Option<cues::Source>,
    transfer: Option<art::Transfer>,
    pub description: String,
}

impl Scene {
    fn stage_command(&self, change_blur: bool, stopped: &dyn Fn() -> bool) -> Result<(Project, Vec<Frame>, String), String> {
        if let Some(plan) = &self.surface {
            return surface::stage(&self.target, &self.offer, plan, stopped);
        }
        stage(&self.target, &self.offer.tool.command, change_blur, stopped)
    }

    pub fn is_reveal(&self) -> bool {
        matches!(self.offer.tool.command, Command::Reveal(_))
    }

    pub fn is_duplicate(&self) -> bool {
        matches!(self.offer.tool.command, Command::Duplicate { .. })
    }
    pub fn is_clone_keys(&self) -> bool {
        matches!(self.offer.tool.command, Command::CloneKeys { .. })
    }

    pub fn is_shake(&self) -> bool {
        matches!(self.offer.tool.command, Command::Shake(_))
    }

    pub fn is_surface(&self) -> bool {
        matches!(self.offer.tool.command, Command::Surface(_))
    }
    pub fn is_delivery(&self) -> bool {
        matches!(self.offer.tool.command, Command::Delivery(_))
    }

    pub fn is_guides(&self) -> bool {
        matches!(self.offer.tool.command, Command::Guides(_))
    }
    pub fn is_flow(&self) -> bool {
        matches!(self.offer.tool.command, Command::Flow(_))
    }

    pub fn is_lighting(&self) -> bool {
        matches!(self.offer.tool.command, Command::Lighting { .. })
    }

    pub fn is_mix(&self) -> bool {
        matches!(self.offer.tool.command, Command::Mix(_))
    }

    pub fn is_wipe(&self) -> bool {
        matches!(self.offer.tool.command, Command::Wipe(_))
    }

    pub fn is_picture(&self) -> bool {
        matches!(self.offer.tool.command, Command::Picture(_))
    }

    pub fn cue_kind(&self) -> Option<CueKind> {
        CueKind::of(&self.offer.tool.command)
    }
    pub fn needs_cue(&self) -> Option<CueKind> {
        self.cue_kind().filter(|_| self.cue.is_none())
    }
    pub fn needs_file(&self) -> bool {
        matches!(self.offer.tool.command, Command::Art { .. }) && self.transfer.is_none()
    }
    pub fn apply_label(&self) -> &'static str {
        if matches!(self.offer.tool.command, Command::TileMotion(_)) {
            return "Add Looping Texture";
        }
        if self.is_reveal() {
            return "Add Connected Reveal";
        }
        if self.is_duplicate() {
            return "Duplicate Compositions";
        }
        if let Command::Filter(settings) = self.offer.tool.command {
            return filter::label(settings);
        }
        if self.is_clone_keys() {
            return "Clone Selected Keys";
        }
        if self.is_flow() {
            return "Bake Movie Motion";
        }
        if self.is_lighting() {
            return "Apply Lights and Material";
        }
        if self.is_mix() {
            return "Apply Layer Blend";
        }
        if self.is_wipe() {
            return "Apply Smooth Wipe";
        }
        if let Some(kind) = self.cue_kind() {
            return kind.label();
        }
        if self.is_shake() {
            return "Apply Shake";
        }
        if self.upgrades_surface() {
            return "Upgrade Surface Mesh";
        }
        if let Some(plan) = &self.surface {
            return if plan.replace { "Regenerate Surface Mesh" } else { "Add Surface Mesh" };
        }
        if self.is_delivery() {
            return "Add Unchecked Render Queue Item";
        }
        if self.is_guides() {
            return "Add Composition Guides";
        }
        match self.transfer {
            Some(art::Transfer::Export(_)) => "Export Outlines to New File",
            Some(art::Transfer::Import(..)) => "Append Add Masks",
            None if matches!(self.offer.tool.command, Command::Emitter(_)) => "Add Particle Layer",
            None => "Apply Scene Keys",
        }
    }
}

pub struct Permission {
    grant: ToolGrant<LayerTarget>,
    change_blur: bool,
    particle_motion: Option<ParticleMotion>,
    movie: Option<flow::Stamp>,
    reveal_file: Option<effectcraft_render::reads::FileStamp>,
    wipe_files: Option<wipe::Approvals>,
    scene: Scene,
}

impl Permission {
    pub fn changes_blur(&self) -> bool {
        self.change_blur
    }

    pub fn cancel(&self) {
        self.grant.cancel();
    }
}

pub struct Frame {
    pub seconds: f64,
    pub particles: Vec<([f64; 2], f32, f32)>,
    pub lines: Vec<Vec<[f64; 2]>>,
    pub detail: String,
}

pub struct Preview {
    filter_files: effectcraft_render::reads::ReadFiles,
    ticket: Ticket,
    output: Option<Vec<u8>>,
    images: Vec<wipe::Image>,
    project: Project,
    frames: Vec<Frame>,
    pub summary: String,
}

impl Preview {
    pub fn wipe_image(&self, index: usize) -> Option<([usize; 2], &[u8])> {
        self.images.get(index).map(|image| (image.size, image.rgba.as_slice()))
    }

    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }
}

impl Session {
    pub(super) fn scene_target(&self) -> Result<LayerTarget, String> {
        let layers = self.state.selected_layers.as_slice();
        Ok(LayerTarget {
            project: self.project.clone(),
            revision: self.revision,
            comp: self.active_comp_id().ok_or("Open a composition.")?,
            // Composition-only point and line emitters have no source layer.
            layer: layers.first().copied().unwrap_or(effectcraft_project::LayerId(0)),
            layers: layers.into(),
            keys: self.state.selected_keys.as_slice().into(),
            timeline: true,
            selection_epoch: self.plugin_selection_epoch,
            render_context: preview::RenderContext::capture(self),
            time: self.time(),
            camera: None,
        })
    }

    pub fn scene_offer(&self) -> Result<Scene, String> {
        let offer = self.plugin_review.tool_offer(Host::EffectCraft)?;
        if matches!(offer.tool.command, Command::Inspect(_)) {
            return Err("Use Inspect for a read-only composition check.".into());
        }
        if matches!(offer.tool.command, Command::RemoveMarker { .. }) {
            return Err("Choose one composition marker in the private removal dialog.".into());
        }
        let target = self.scene_target()?;
        let comp = target.project.comp(target.comp).ok_or("Missing composition.")?;
        let plan = match &offer.tool.command {
            Command::Duplicate { depth } => Some(duplicate::describe(&target, *depth)?),
            Command::CloneKeys { offset_frames } => Some(clone_keys::describe(&target, *offset_frames)?),
            Command::TileMotion(settings) => Some(tile::describe(&target, settings)?),
            Command::Reveal(settings) => Some(reveal::describe(&target, settings)?),
            Command::Filter(settings) => Some(filter::describe(&target, *settings)?),
            Command::Delivery(_) if self.is_rendering() => return Err("Wait for the render queue to finish.".into()),
            Command::Delivery(request) => Some(delivery::describe(&target, request)?),
            Command::Flow(settings) => Some(flow::describe(&target, *settings)?),
            Command::Lighting { .. } => Some(lighting::describe(&target, &offer.tool.command)?),
            Command::Mix(settings) => Some(mix::describe(&target, *settings)?),
            Command::Guides(settings) => Some(guides::describe(&target, settings)?),
            _ => None,
        };
        if let Some(description) = plan {
            return Ok(Scene { surface: None, offer, target, description, vertices: vec![], cue: None, transfer: None });
        }
        if CueKind::of(&offer.tool.command).is_some() {
            let description = cues::describe(&target, &offer.tool.command)?;
            return Ok(Scene { surface: None, offer, target, description, vertices: vec![], cue: None, transfer: None });
        }
        if comp.pixel_aspect != 1.0 {
            return Err("Choose a square-pixel composition.".into());
        }
        if let Command::Shake(shake) = &offer.tool.command {
            let description = shake::describe(&target, shake)?;
            return Ok(Scene { surface: None, offer, target, description, vertices: vec![], cue: None, transfer: None });
        }
        if let Command::Surface(surface) = &offer.tool.command {
            let plan = surface::Plan::new(&target, &offer, surface)?;
            let description = plan.describe(&target)?;
            return Ok(Scene { surface: Some(plan), offer, target, description, vertices: vec![], cue: None, transfer: None });
        }
        if let Command::Wipe(settings) = &offer.tool.command {
            let description = wipe::describe(&target, *settings)?;
            return Ok(Scene { surface: None, offer, target, description, vertices: vec![], cue: None, transfer: None });
        }
        if let Command::Picture(settings) = &offer.tool.command {
            let description = picture::describe(&target, *settings)?;
            return Ok(Scene { surface: None, offer, target, description, vertices: vec![], cue: None, transfer: None });
        }
        if target.layers.len() > bodies::MAX_BODIES {
            return Err("Select at most sixteen layers.".into());
        }
        let start = target.time;
        if let Command::Emitter(e) = &offer.tool.command {
            let vertices = self.state.selected_vertices.clone();
            let description = particles::describe(&target, e, &vertices)?;
            return Ok(Scene { surface: None, offer, target, description, vertices, cue: None, transfer: None });
        }
        if target.layers.is_empty() {
            return Err("Select the scene layers in role order.".into());
        }
        if let Command::Art { fit } = offer.tool.command {
            let l = art::layer(&target)?;
            if start < Tick::ZERO || start >= comp.duration {
                return Err("Move the playhead inside the composition.".into());
            }
            let description = format!(
                "Composition #{} · {} × {} · {} (#{}) · {:.4} s. Import placement: {}. Export samples whole masks with selected vertices. No styling, feather, inversion, timing or links transfer.",
                target.comp.0,
                comp.width,
                comp.height,
                l.name,
                target.layer.0,
                start.seconds(),
                if fit { "stretch to canvas" } else { "preserve pixels" }
            );
            return Ok(Scene { surface: None, offer, target, description, vertices: self.state.selected_vertices.clone(), cue: None, transfer: None });
        }
        let (roles, end, settings) = match &offer.tool.command {
            Command::Rig(r) => {
                if target.layers.len() != 5 {
                    return Err("Select five layers in order — root, elbow, tip, target and pole.".into());
                }
                let times = rig_times(&target)?;
                (
                    Some(["Root · Rotation", "Elbow · Position and Rotation", "Tip · Position", "Target · read only", "Pole · read only"]),
                    *times.last().ok_or("Empty bake.")?,
                    format!("Bend {:?}, offset {:?} px, pole deadband {} px · {} frames", r.bend, r.target_offset, r.pole_deadband, times.len()),
                )
            }
            Command::Bodies(s) => {
                s.validate()?;
                if s.joints.iter().any(|j| j.a.max(j.b) >= target.layers.len()) {
                    return Err("Select a solid for each joint slot.".into());
                }
                let mut settings = format!(
                    "Position and Rotation · {} steps at {} Hz, stride {} · gravity {:?}, floor {}, bounce {}, friction {}, force {}, seed {}",
                    s.steps,
                    bodies::HZ,
                    s.stride,
                    s.gravity,
                    s.floor,
                    s.bounce,
                    s.friction,
                    s.force,
                    s.seed
                );
                for j in &s.joints {
                    settings.push_str(&format!("\nJoint {} {:?} ↔ {} {:?} · {} px", j.a, j.anchor_a, j.b, j.anchor_b, j.length));
                }
                (None, start + body_time(s.steps), settings)
            }
            _ => return Err("Choose a rig or rigid body tool.".into()),
        };
        if start < Tick::ZERO || end >= comp.duration {
            return Err("Move the playhead earlier so the bake fits in the composition.".into());
        }
        let mut description = format!(
            "{} · #{} · {:.4}–{:.4} s\n{settings}",
            target.project.item(target.comp).ok_or("Missing composition.")?.name,
            target.comp.0,
            start.seconds(),
            end.seconds()
        );
        for (i, &id) in target.layers.iter().enumerate() {
            if target.layers[..i].contains(&id) {
                return Err("Each role needs a distinct layer.".into());
            }
            let l = comp.layer(id).ok_or("Missing selection.")?;
            let control = roles.is_some() && i >= 3;
            if l.parent.is_some()
                || l.switches.three_d
                || l.switches.adjustment
                || !matches!(l.auto_orient, AutoOrient::Off)
                || matches!(l.source, LayerSource::Camera | LayerSource::Light { .. })
                || (!control && l.switches.locked)
                || !l.is_active_at(start)
                || !l.is_active_at(end)
                || !l.stretch.is_finite()
                || l.stretch <= 0.0
            {
                return Err(format!(
                    "{} needs an independent 2D transform, positive stretch and coverage of the bake. Unlock driven layers and turn off auto-orientation.",
                    l.name
                ));
            }
            let tr = l.transform().ok_or("Missing transform.")?;
            if tr.get("positionX").is_some() {
                return Err("Join Position dimensions first.".into());
            }
            for name in ["anchor", "scale", "position", "rotation"] {
                let p = tr.get(name).ok_or("Missing transform property.")?;
                if p.expr.is_some() || (!(control && name == "position") && !p.keys.is_empty()) {
                    return Err(format!("{} · {name} must be static. Only target and pole Position may have keys. Expressions are unsupported.", l.name));
                }
            }
            let [x, y] = point(l, "scale", start)?;
            if x.abs() < 1e-6 || y.abs() < 1e-6 {
                return Err("Use nonzero scale on both axes.".into());
            }
            if roles.is_none() {
                body(&target, l)?;
            }
            description.push_str(&format!("\n{i} · {} · {} (#{})", roles.map_or("Solid", |r| r[i]), l.name, id.0));
        }
        Ok(Scene { surface: None, offer, target, description, vertices: vec![], cue: None, transfer: None })
    }

    pub fn choose_scene_art(&self, mut scene: Scene, path: std::path::PathBuf, export: bool) -> Result<Scene, String> {
        self.check_scene(&scene, None)?;
        if !scene.needs_file() || self.command_gate.is_some() {
            return Err("Choose a fresh path transfer on the desktop.".into());
        }
        scene.transfer = Some(if export {
            let mut ids = Vec::new();
            for v in &scene.vertices {
                if !ids.contains(&v.mask) {
                    ids.push(v.mask);
                }
                if ids.len() > 64 {
                    return Err("Choose at most 64 masks.".into());
                }
            }
            if ids.is_empty() {
                return Err("Select at least one mask vertex first.".into());
            }
            scene.description.push_str(&format!("\nExport masks {ids:?} to a new file · {}", path.display()));
            art::Transfer::Export(path)
        } else {
            let input = art::read(&path)?;
            scene.description.push_str(&format!(
                "\nAppend Add masks from {} · {:?} · {:?} · SHA-256 {}",
                path.display(),
                input.art().origin,
                input.art().canvas,
                input.digest()
            ));
            art::Transfer::Import(path, std::sync::Arc::new(input), self.prefs.appearance.cycle_mask_colors)
        });
        Ok(scene)
    }

    pub fn check_scene(&self, scene: &Scene, permission: Option<&Permission>) -> Result<(), String> {
        if scene.is_delivery() && self.is_rendering() {
            return Err("Wait for the render queue to finish and review again.".into());
        }
        let current = self.scene_target()?;
        if matches!(scene.offer.tool.command, Command::Art { .. } | Command::Emitter(_)) && scene.vertices != self.state.selected_vertices
            || self.plugin_review_status().as_ref() != Some(&scene.offer.status)
            || current != scene.target
            || !scene.offer.is_current(&self.plugin_review)
        {
            return Err("Selection, project, playhead or package changed. Review again.".into());
        }
        if let Some(p) = permission {
            if scene.surface_settings() != p.scene.surface_settings() {
                return Err("Surface settings changed. Enable and preview again.".into());
            }
            p.grant.check(&self.plugin_review, &current)?;
        }
        Ok(())
    }

    pub fn enable_scene(&self, scene: &Scene) -> Result<Permission, String> {
        self.check_scene(scene, None)?;
        if scene.is_picture() || scene.needs_cue().is_some() || scene.needs_file() || self.command_gate.is_some() {
            return Err("Choose and enable the tool from the desktop.".into());
        }
        if let Some(plan) = &scene.surface {
            plan.settings.validate()?;
        }
        let grant = self.plugin_review.enable_tool(&scene.offer, scene.target.clone())?;
        let movie = match scene.offer.tool.command {
            Command::Flow(settings) => Some(flow::stamp(&scene.target, settings)?),
            _ => None,
        };
        let reveal_file = if scene.is_reveal() { reveal::approve(&scene.target)? } else { None };
        Ok(Permission {
            grant,
            movie,
            reveal_file,
            wipe_files: wipe::Approvals::for_scene(scene)?,
            scene: scene.clone(),
            change_blur: false,
            particle_motion: None,
        })
    }

    pub fn enable_shake_with_blur_change(&self, scene: &Scene) -> Result<Permission, String> {
        if !scene.is_shake() {
            return Err("Choose a shake package first.".into());
        }
        let mut permission = self.enable_scene(scene)?;
        permission.change_blur = true;
        Ok(permission)
    }

    pub fn preview_scene(&self, p: &Permission, wake: impl FnOnce() + Send + 'static) -> Result<PreviewTask<Preview>, String> {
        self.preview_scene_with_beats(p, BeatOptions::default(), wake)
    }

    pub fn preview_scene_with_beats(&self, p: &Permission, beats: BeatOptions, wake: impl FnOnce() + Send + 'static) -> Result<PreviewTask<Preview>, String> {
        self.check_scene(&p.scene, Some(p))?;
        if let Some(approved) = p.wipe_approvals()
            && (self.command_gate.is_some() || approved != [true, true])
        {
            return Err("Approve both wipe files in the desktop dialog.".into());
        }
        let ticket = p.grant.begin(&self.plugin_review, &self.scene_target()?)?;
        p.scene.check_upgrade_source().inspect_err(|_| p.cancel())?;
        match &p.scene.offer.tool.command {
            Command::Reveal(settings) => return filter::preview(p, ticket, reveal::job(self, p.scene.target.clone(), settings.clone(), p.reveal_file), wake),
            Command::Filter(settings) => return filter::preview(p, ticket, filter::job(self, p.scene.target.clone(), *settings), wake),
            _ => {}
        }
        let scene = p.scene.clone();
        let change_blur = p.change_blur;
        let particle_motion = p.particle_motion;
        let movie = p.movie;
        let wipe_files = p.wipe_files.clone();
        let footage = self.review_footage();
        let cancellation = p.grant.cancellation();
        PreviewTask::start_reviewed(
            &p.scene.offer.status.digest,
            move |stop| {
                let stopped = || ticket.is_cancelled() || stop.load(std::sync::atomic::Ordering::Acquire);
                let mut images = Vec::new();
                let (project, frames, summary, output) = if let Command::Flow(settings) = &scene.offer.tool.command {
                    let stamp = movie.ok_or("Missing approved movie.")?;
                    let _request = cancellation.for_request(stop.clone())?;
                    let reader = effectcraft_render::CancellableFootage { inner: footage.as_ref(), cancel: stop.clone() };
                    let staged = flow::stage(&scene.target, *settings, stamp, &reader, &stopped)?;
                    images = staged.images;
                    (staged.project, staged.frames, staged.summary, None)
                } else if let Command::TileMotion(settings) = &scene.offer.tool.command {
                    let request = cancellation.for_request(stop.clone())?;
                    let staged = tile::stage(&scene.target, settings, &|| stopped() || request.is_cancelled())?;
                    images = staged.images;
                    (staged.project, staged.frames, staged.summary, None)
                } else if scene.is_lighting() {
                    let request = cancellation.for_request(stop.clone())?;
                    let staged = lighting::stage(&scene.target, &scene.offer.tool.command, &|| stopped() || request.is_cancelled())?;
                    images = staged.images;
                    (staged.project, staged.frames, staged.summary, None)
                } else if let Command::Mix(settings) = &scene.offer.tool.command {
                    let staged = mix::stage(&scene.target, *settings, &stopped)?;
                    images = staged.images;
                    (staged.project, staged.frames, staged.summary, None)
                } else if let Command::Wipe(settings) = &scene.offer.tool.command {
                    let staged = if let Some(files) = wipe_files {
                        let request = cancellation.for_request(stop.clone())?;
                        let reader = effectcraft_render::CancellableFootage { inner: footage.as_ref(), cancel: stop.clone() };
                        wipe::stage_files(&scene.target, *settings, &files, &reader, &|| stopped() || request.is_cancelled())?
                    } else {
                        wipe::stage(&scene.target, *settings, &stopped)?
                    };
                    images = staged.images;
                    (staged.project, staged.frames, staged.summary, None)
                } else if let Some(source) = &scene.cue {
                    let (project, frames, summary) = cues::stage(&scene, source, &beats, &stopped)?;
                    (project, frames, summary, None)
                } else if scene.transfer.is_some() {
                    art::stage(&scene, &stopped)?
                } else if let Command::Emitter(e) = &scene.offer.tool.command {
                    let adjusted = particle_motion.map(|motion| motion.resolve(e));
                    let (project, frames, summary) = particles::stage(&scene, adjusted.as_ref().unwrap_or(e), &stopped)?;
                    (project, frames, summary, None)
                } else {
                    let (project, frames, summary) = scene.stage_command(change_blur, &stopped)?;
                    (project, frames, summary, None)
                };
                if stopped() {
                    return Err("Cancelled.".into());
                }
                Ok(Preview { filter_files: Default::default(), ticket, project, frames, summary, output, images })
            },
            wake,
        )
    }

    pub fn apply_scene(&mut self, p: Permission, preview: Preview) -> Result<(), String> {
        if preview.needs_filter_check() {
            return Err("Check filter sources before applying.".into());
        }
        if p.wipe_files.is_some() {
            return Err("Verify both wipe inputs before applying.".into());
        }
        if p.scene.cue.is_some() {
            return Err("Verify the cue source before applying.".into());
        }
        self.commit_scene(p, preview)
    }

    fn commit_scene(&mut self, p: Permission, preview: Preview) -> Result<(), String> {
        if self.command_gate.is_some() {
            return Err("Apply from the desktop dialog.".into());
        }
        self.check_scene(&p.scene, Some(&p))?;
        p.scene.check_upgrade_source()?;
        if let Command::Flow(settings) = p.scene.offer.tool.command {
            p.movie.ok_or("Missing approved movie.")?.verify(&p.scene.target, settings)?;
        }
        if p.scene.is_reveal() && reveal::approve(&p.scene.target)? != p.reveal_file {
            return Err("Reveal source changed. Reload and review again.".into());
        }
        p.grant.finish(&self.plugin_review, &self.scene_target()?, &preview.ticket)?;
        let label = match &p.scene.transfer {
            Some(art::Transfer::Export(path)) => return art::save(path, preview.output.as_deref().ok_or("Missing export preview.")?),
            Some(art::Transfer::Import(path, input, _)) => {
                if art::read(path)?.digest() != input.digest() {
                    return Err("Path file changed. Review again.".into());
                }
                "Append Add Masks"
            }
            None => p.scene.apply_label(),
        };
        self.edit(label, None, |project, _| {
            *project = preview.project;
            Ok(())
        })
        .map_err(|e| e.to_string())
    }
}

fn body_time(step: u32) -> Tick {
    Tick::from_units(i64::from(step), i64::from(bodies::HZ))
}

fn rig_times(t: &LayerTarget) -> Result<Vec<Tick>, String> {
    let comp = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let end = comp.work_area.1.min(comp.duration);
    let mut times = Vec::new();
    for i in 0..=rig::MAX_SAMPLES {
        let at = t.time + comp.frame_rate.tick_of(i as i64);
        if at >= end {
            break;
        }
        if i == rig::MAX_SAMPLES {
            return Err("Shorten the work area to at most 4096 frames.".into());
        }
        times.push(at);
    }
    if times.is_empty() {
        return Err("Move the playhead before the end of the work area.".into());
    }
    Ok(times)
}

fn point(l: &Layer, name: &str, at: Tick) -> Result<rig::Point, String> {
    match l.transform().and_then(|tr| tr.get(name)).map(|p| p.value_at(l.layer_time(at))) {
        Some(Value::Vec3([x, y, _])) if x.is_finite() && y.is_finite() => Ok([x, y]),
        _ => Err(format!("{} needs a finite {name}.", l.name)),
    }
}

fn rotation(l: &Layer) -> Result<f64, String> {
    match l.transform().and_then(|tr| tr.get("rotation")).map(|p| &p.value) {
        Some(Value::Scalar(r)) if r.is_finite() => Ok(*r),
        _ => Err("Missing finite rotation.".into()),
    }
}

fn body(t: &LayerTarget, l: &Layer) -> Result<bodies::Body, String> {
    let LayerSource::Solid { item } = l.source else {
        return Err("Select rectangular solids for body slots.".into());
    };
    let Some(ItemKind::Solid(s)) = t.project.item(item).map(|i| &i.kind) else {
        return Err("Missing solid.".into());
    };
    if s.pixel_aspect != 1.0 {
        return Err("Use square-pixel solids.".into());
    }
    let [w, h] = [f64::from(s.width), f64::from(s.height)];
    let [ax, ay] = point(l, "anchor", t.time)?;
    let [sx, sy] = point(l, "scale", t.time)?;
    let vertices = [[0., 0.], [w, 0.], [w, h], [0., h]].map(|[x, y]| [(x - ax) * sx / 100., (y - ay) * sy / 100.]).to_vec();
    Ok(bodies::Body { vertices, position: point(l, "position", t.time)?, degrees: rotation(l)?, mass: 1., pinned: false, velocity: [0.; 2], spin: 0. })
}

fn write(project: &mut Project, t: &LayerTarget, i: usize, at: Tick, position: Option<rig::Point>, degrees: Option<f64>) -> Result<(), String> {
    let id = *t.layers.get(i).ok_or("Missing role.")?;
    let l = project.comp_mut(t.comp).and_then(|c| c.layer_mut(id)).ok_or("Missing layer.")?;
    let time = l.layer_time(at);
    let tr = l.props.sub_mut("transform").ok_or("Missing transform.")?;
    for (name, on) in [("position", position.is_some()), ("rotation", degrees.is_some())] {
        if !on {
            continue;
        }
        let p = tr.prop_mut(name).ok_or("Missing channel.")?;
        if p.expr.is_some() || p.static_only || p.hold_only || p.keys.last().is_some_and(|k| k.time >= time) {
            return Err("Cannot insert ordered linear keys on this channel.".into());
        }
        let value = match (name, &p.value, position, degrees) {
            ("position", Value::Vec3([_, _, z]), Some([x, y]), _) => Value::Vec3([x, y, *z]),
            ("rotation", Value::Scalar(_), _, Some(r)) => Value::Scalar(r),
            _ => return Err("Invalid transform channel.".into()),
        };
        let mut key = Keyframe::new(time, value);
        key.spatial_auto = false;
        p.keys.push(key);
    }
    Ok(())
}

fn stage(t: &LayerTarget, command: &Command, change_blur: bool, stopped: &dyn Fn() -> bool) -> Result<(Project, Vec<Frame>, String), String> {
    if stopped() {
        return Err("Cancelled.".into());
    }
    let comp = t.project.comp(t.comp).ok_or("Missing composition.")?;
    if let Command::Shake(shake) = command {
        return shake::stage(t, shake, change_blur, stopped);
    }
    match command {
        Command::Duplicate { depth } => return duplicate::stage(t, *depth, stopped),
        Command::CloneKeys { offset_frames } => return clone_keys::stage(t, *offset_frames, stopped),
        Command::Delivery(request) => return delivery::stage(t, request),
        Command::Guides(settings) => return guides::stage(t, settings, stopped),
        _ => {}
    }
    let layers = t.layers.iter().map(|&id| comp.layer(id).ok_or("Missing layer.")).collect::<Result<Vec<_>, _>>()?;
    let mut project = (*t.project).clone();
    let mut frames = Vec::new();
    let summary = match command {
        Command::Rig(r) => {
            let &[root, elbow, tip, target, pole] = layers.as_slice() else {
                return Err("Select five layers.".into());
            };
            let bindings = rig::Bindings { root: root.id.0, elbow: elbow.id.0, tip: tip.id.0, target: target.id.0, pole: pole.id.0 };
            let rest = rig::Rest {
                root: point(root, "position", t.time)?,
                elbow: point(elbow, "position", t.time)?,
                tip: point(tip, "position", t.time)?,
                rotation: [rotation(root)?, rotation(elbow)?],
            };
            let mut samples = Vec::new();
            for at in rig_times(t)? {
                if stopped() {
                    return Err("Cancelled.".into());
                }
                let aim = point(target, "position", at)?;
                if (aim[0] + r.target_offset[0] - rest.root[0]).hypot(aim[1] + r.target_offset[1] - rest.root[1]) < 1e-8 {
                    return Err("The target coincides with the root. Move it or change its offset.".into());
                }
                samples.push(rig::Sample { tick: at.0, target: aim, pole: point(pole, "position", at)? });
            }
            let poses = r.bake(bindings, rest, &samples, stopped)?;
            let mut clamped = 0;
            for p in poses {
                if stopped() {
                    return Err("Cancelled.".into());
                }
                let at = Tick(p.tick);
                write(&mut project, t, 0, at, None, Some(p.rotation[0]))?;
                write(&mut project, t, 1, at, Some(p.elbow), Some(p.rotation[1]))?;
                write(&mut project, t, 2, at, Some(p.tip), None)?;
                clamped += usize::from(p.clamped);
                frames.push(Frame {
                    particles: vec![],
                    seconds: at.seconds(),
                    lines: vec![vec![rest.root, p.elbow, p.tip]],
                    detail: format!(
                        "Elbow {:.1}, {:.1} · tip {:.1}, {:.1} · rotations {:.1}°, {:.1}°",
                        p.elbow[0], p.elbow[1], p.tip[0], p.tip[1], p.rotation[0], p.rotation[1]
                    ),
                });
            }
            format!("{} keys · {clamped} frames limited by reach", frames.len() * 4)
        }
        Command::Bodies(s) => {
            let input = layers.iter().map(|l| body(t, l)).collect::<Result<Vec<_>, _>>()?;
            let bake = s.bake(&input, stopped)?;
            for sample in bake.samples {
                if stopped() {
                    return Err("Cancelled.".into());
                }
                let at = t.time + body_time(sample.tick);
                let mut lines = Vec::new();
                let mut detail = String::new();
                for (i, (p, b)) in sample.poses.iter().zip(&input).enumerate() {
                    write(&mut project, t, i, at, Some(p.position), Some(p.degrees))?;
                    let [x, y] = p.position;
                    let (sin, cos) = p.degrees.to_radians().sin_cos();
                    let mut outline = b.vertices.iter().map(|&[a, b]| [x + a * cos - b * sin, y + a * sin + b * cos]).collect::<Vec<_>>();
                    if let Some(&first) = outline.first() {
                        outline.push(first);
                    }
                    lines.push(outline);
                    detail.push_str(&format!("{i} · {x:.1}, {y:.1} · {:.1}°  ", p.degrees));
                }
                frames.push(Frame { particles: vec![], seconds: at.seconds(), lines, detail });
            }
            format!("{} keys · {} contact starts", frames.len() * input.len() * 2, bake.events.len())
        }
        _ => return Err("Unsupported scene operation.".into()),
    };
    Ok((project, frames, summary))
}

#[cfg(test)]
mod tests;
