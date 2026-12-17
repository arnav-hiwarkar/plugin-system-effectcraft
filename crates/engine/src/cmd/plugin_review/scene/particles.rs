//! Bake the finite SDK schedule into ordinary shape groups and layer markers.
//! Hold keys preserve floor(local_seconds * HZ) even between composition frames.
use super::{Command, Frame, Keyframe, LayerSource, LayerTarget, Permission, Preview, Project, Scene, Session, Tick, Value, art};
use craft_plugin_review::field::emitter::{Emitter, Geometry, HZ, Kind, MAX_PIXELS, Mask};
use effectcraft_project::{
    Marker,
    build::{self, Ids},
};

/// Only motion can change. Source, timing and geometry stay in the signed-off offer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleMotion {
    pub seed: u32,
    pub acceleration: [f32; 2],
    pub drag: f32,
}

impl From<&Emitter> for ParticleMotion {
    fn from(e: &Emitter) -> Self {
        Self { seed: e.seed, acceleration: e.acceleration, drag: e.drag }
    }
}

impl ParticleMotion {
    pub(super) fn resolve(self, source: &Emitter) -> Emitter {
        Emitter { seed: self.seed, acceleration: self.acceleration, drag: self.drag, ..source.clone() }
    }
}

impl Scene {
    pub fn particle_defaults(&self) -> Option<ParticleMotion> {
        match &self.offer.tool.command {
            Command::Emitter(e) => Some(e.into()),
            _ => None,
        }
    }

    /// Index the exact native markers once when a bake arrives. Coincident events
    /// share one marker, including deaths on the exclusive out point.
    pub fn particle_event_ticks(&self, preview: &Preview) -> Vec<usize> {
        if self.particle_defaults().is_none() {
            return Vec::new();
        }
        let Some(layer) = preview.project.comp(self.target.comp).and_then(|c| c.layers.first()) else {
            return Vec::new();
        };
        layer.markers.iter().filter_map(|m| usize::try_from(m.time.to_units_floor(i64::from(HZ))).ok()).filter(|&tick| tick < preview.frames.len()).collect()
    }
}

impl Session {
    pub fn enable_particles(&self, scene: &Scene, motion: ParticleMotion) -> Result<Permission, String> {
        let Command::Emitter(source) = &scene.offer.tool.command else { return Err("Choose a particle emitter.".into()) };
        motion.resolve(source).validate()?;
        let mut permission = self.enable_scene(scene)?;
        permission.particle_motion = Some(motion);
        Ok(permission)
    }
}

fn time(tick: u32) -> Tick {
    Tick::from_units(i64::from(tick), i64::from(HZ))
}

pub(super) fn describe(t: &LayerTarget, e: &Emitter, vertices: &[crate::VertexRef]) -> Result<String, String> {
    e.validate()?;
    let comp = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let births = e.burst + (e.rate * e.duration).div_ceil(HZ);
    if births > 256 || births * e.lifetime > 32768 {
        return Err("Reduce the emitter to 256 births and 32,768 live particle samples per edit.".into());
    }
    let last = if e.rate == 0 { 0 } else { (births - e.burst - 1) * HZ / e.rate };
    let end = t.time + time(last + e.lifetime);
    if t.time < Tick::ZERO || end > comp.duration {
        return Err("Move the playhead earlier so the full emitter fits.".into());
    }
    let source = match e.geometry {
        Geometry::Mask => {
            let layer = art::layer(t)?;
            let v = vertices.first().ok_or("Select a vertex on one closed manual mask.")?;
            if vertices.iter().any(|r| r.mask != v.mask || r.layer != t.layer) {
                return Err("Select vertices from only one mask.".into());
            }
            if comp.width.max(comp.height) > 8192 || u64::from(comp.width) * u64::from(comp.height) > MAX_PIXELS as u64 {
                return Err("Mask emission supports up to 8192 per side and 4,194,304 composition pixels.".into());
            }
            format!(
                "Freeze closed mask #{} on {} (#{}) at the playhead. Use filled outline coverage only, ignoring feather, expansion, inversion, opacity and mask mode.",
                v.mask, layer.name, t.layer.0
            )
        }
        shape => format!("Use {shape:?} in normalized composition coordinates. No layer pixels or masks are read."),
    };
    Ok(format!(
        "Composition #{} · {} × {} · {:.4}–{:.4} s\n{source}\nAdd one shape layer with {births} white circles, held Position and Opacity keys at {HZ} Hz and ordered birth/death markers. Undo removes the layer.\nPackage defaults · seed {} · burst {} · rate {}/s · duration {} ticks · lifetime {} ticks · velocity {:?} · jitter {:?} · acceleration {:?} · drag {} · radius {} px",
        t.comp.0,
        comp.width,
        comp.height,
        t.time.seconds(),
        end.seconds(),
        e.seed,
        e.burst,
        e.rate,
        e.duration,
        e.lifetime,
        e.velocity,
        e.jitter,
        e.acceleration,
        e.drag,
        e.radius
    ))
}

fn coverage(scene: &Scene, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, String> {
    let t = &scene.target;
    let source = art::selected(t, &scene.vertices, stop)?;
    let [path] = source.subpaths.as_slice() else { return Err("Select one mask.".into()) };
    if !path.closed {
        return Err("Close the emitter mask first.".into());
    }
    let curve = effectcraft_path::to_kurbo(&art::native(path));
    let [w, h] = source.canvas;
    if stop() {
        return Err("Cancelled.".into());
    }
    let fill = effectcraft_path::fill_coverage(&[curve], &art::matrix(t)?, w, h, effectcraft_path::FillRule::NonZero);
    let mut alpha = Vec::with_capacity(fill.data.len());
    for chunk in fill.data.chunks(1024) {
        if stop() {
            return Err("Cancelled.".into());
        }
        alpha.extend(chunk.iter().map(|a| (255. * a).round() as u8));
    }
    Ok(alpha)
}

pub(super) fn stage(scene: &Scene, e: &Emitter, stop: &dyn Fn() -> bool) -> Result<(Project, Vec<Frame>, String), String> {
    let t = &scene.target;
    describe(t, e, &scene.vertices)?;
    let comp = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let [w, h] = [f64::from(comp.width), f64::from(comp.height)];
    let alpha = (e.geometry == Geometry::Mask).then(|| coverage(scene, stop)).transpose()?;
    let plan = e.prepare(alpha.as_ref().map(|a| Mask { width: comp.width as usize, height: comp.height as usize, alpha: a }), stop)?;
    drop(alpha);
    if stop() {
        return Err("Cancelled.".into());
    }
    let count = plan.events().len() / 2;
    let mut project = (*t.project).clone();
    let mut layer = build::layer(&mut project, comp, &comp.unique_layer_name("Particles"), LayerSource::Shape, (0, 0), None);
    layer.in_point = t.time;
    layer.start_time = t.time;
    layer.out_point = t.time + time(plan.end_tick());
    layer.props.prop_mut("transform/position").ok_or("Missing layer position.")?.value = Value::Vec3([0.; 3]);
    let mut ids = Ids(&mut project.next_id);
    let radius = f64::from(e.radius);
    let mut groups: Vec<effectcraft_project::PropGroup> = Vec::with_capacity(count);
    let mut frames = Vec::with_capacity(plan.end_tick() as usize + 1);
    let mut events = plan.events().iter().peekable();
    for tick in 0..=plan.end_tick() {
        let at = time(tick);
        let mut labels = Vec::new();
        while let Some(event) = events.next_if(|event| event.tick == tick) {
            if stop() {
                return Err("Cancelled.".into());
            }
            labels.push(format!("{:?} {}", event.kind, event.id));
            match event.kind {
                Kind::Birth => {
                    let ellipse = build::shape_ellipse(&mut ids, [2. * radius; 2], [0.; 2]);
                    let fill = build::shape_fill(&mut ids, [1.; 4]);
                    let mut g = build::shape_group(&mut ids, &format!("Particle {}", event.id), vec![ellipse, fill]);
                    if tick > 0 {
                        g.prop_mut("transform/opacity").ok_or("Missing opacity.")?.keys.push(Keyframe::new(Tick::ZERO, Value::Scalar(0.)).hold());
                    }
                    groups.push(g);
                }
                Kind::Death => {
                    groups
                        .get_mut(event.id as usize)
                        .and_then(|g| g.prop_mut("transform/opacity"))
                        .ok_or("Missing particle.")?
                        .keys
                        .push(Keyframe::new(at, Value::Scalar(0.)).hold());
                }
            }
        }
        let comment = labels.join(", ");
        if !comment.is_empty() {
            layer.markers.push(Marker { time: at, comment: comment.clone(), ..Default::default() });
        }
        let poses = plan.seek(tick, stop)?;
        let mut particles = Vec::with_capacity(poses.len());
        for pose in &poses {
            if stop() {
                return Err("Cancelled.".into());
            }
            let g = groups.get_mut(pose.id as usize).ok_or("Missing particle.")?;
            let pos = [f64::from(pose.position[0]) * w, f64::from(pose.position[1]) * h];
            g.prop_mut("transform/position").ok_or("Missing position.")?.keys.push(Keyframe::new(at, Value::Vec2(pos)).hold());
            g.prop_mut("transform/opacity").ok_or("Missing opacity.")?.keys.push(Keyframe::new(at, Value::Scalar(f64::from(pose.opacity) * 100.)).hold());
            particles.push((pos, pose.radius, pose.opacity));
        }
        let mut detail = format!("Tick {tick} · {} live", poses.len());
        if let (Some(pose), Some(([x, y], _, _))) = (poses.first(), particles.first()) {
            detail.push_str(&format!(" · #{} at ({x:.1}, {y:.1}) px", pose.id));
        }
        if !comment.is_empty() {
            detail.push_str(" · ");
            detail.push_str(&comment);
        }
        frames.push(Frame { seconds: (t.time + at).seconds(), lines: vec![vec![[0., 0.], [w, 0.], [w, h], [0., h], [0., 0.]]], particles, detail });
    }
    layer.props.sub_mut("contents").ok_or("Missing shape contents.")?.children.extend(groups.into_iter().map(effectcraft_project::Node::from));
    project.comp_mut(t.comp).ok_or("Missing composition.")?.layers.insert(0, layer);
    Ok((
        project,
        frames,
        format!(
            "{count} editable circles · {} ordered events · {HZ} Hz · seed {} · acceleration {:?} · drag {}",
            plan.events().len(),
            e.seed,
            e.acceleration,
            e.drag
        ),
    ))
}
