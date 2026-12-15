use super::camera::{CameraTrack, inverse};
use super::{LayerTarget, Param, Project, Tick, Uid, write_track};
use craft_plugin_review::recipe::{Field, Formation, Instance, Solid};
use effectcraft_geom::{Mat4, Vec3};
use effectcraft_project::{Layer, LayerId, LayerSource, PrimitiveKind, Renderer, build};

pub(super) struct Placement {
    pub layers: Vec<LayerId>,
    pub first_position: Uid,
}

/// The native geometry each solid becomes. `Reviewed` keeps the package's solid; the others are
/// editor choices that leave the package program and its reviewed count unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Reviewed,
    Ring,
    Card,
}

impl Form {
    pub const ALL: [Self; 3] = [Self::Reviewed, Self::Ring, Self::Card];

    pub fn label(self) -> &'static str {
        match self {
            Form::Reviewed => "Package solid",
            Form::Ring => "Ring",
            Form::Card => "Card",
        }
    }

    fn kind(self, shape: Solid) -> PrimitiveKind {
        match (self, shape) {
            (Form::Ring, _) => PrimitiveKind::Torus,
            (Form::Card, _) => PrimitiveKind::Plane,
            (Form::Reviewed, Solid::Cube) => PrimitiveKind::Cube,
            (Form::Reviewed, Solid::Sphere) => PrimitiveKind::Sphere,
            (Form::Reviewed, Solid::Cylinder) => PrimitiveKind::Cylinder,
            (Form::Reviewed, Solid::Cone) => PrimitiveKind::Cone,
        }
    }
}

/// Native layer choices that do not change the package program: a 3D null parent that carries
/// the whole group, the facet count of round solids, the native geometry, per-axis proportions
/// and a seeded per-solid variation of size and proportion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolidLook {
    pub group: bool,
    pub smoothness: u16,
    pub form: Form,
    /// Ring tube thickness as a fraction of the ring's outer radius.
    pub tube: f32,
    /// Width, height and depth proportions, written as the solids' native Scale.
    pub stretch: [f32; 3],
    /// How far each solid's size and proportions vary from the others, 0 for none.
    pub variation: f32,
    pub seed: u16,
}

impl SolidLook {
    pub const SMOOTHNESS: std::ops::RangeInclusive<u16> = 8..=64;
    pub const TUBE: std::ops::RangeInclusive<f32> = 0.1..=0.9;
    pub const STRETCH: std::ops::RangeInclusive<f32> = 0.25..=4.0;
    /// Facets every generated solid may add together: 24 spheres at 64 segments.
    pub const FACETS: u32 = 24 * 64 * 32;
    pub const DEFAULT: Self = Self { group: false, smoothness: 24, form: Form::Reviewed, tube: 0.35, stretch: [1.0; 3], variation: 0.0, seed: 0 };

    /// Facets one solid of `kind` costs at `smoothness` segments.
    fn facets(kind: PrimitiveKind, smoothness: u16) -> u32 {
        let s = u32::from(smoothness);
        match kind {
            PrimitiveKind::Sphere | PrimitiveKind::Torus => s * (s / 2).max(4),
            PrimitiveKind::Cylinder => s * 3,
            PrimitiveKind::Cone => s * 2,
            PrimitiveKind::Cube => 6,
            PrimitiveKind::Plane => 1,
        }
    }

    /// The most segments `count` solids of this look's geometry can use within [`Self::FACETS`].
    pub fn max_smoothness(&self, shape: Solid, count: u8) -> u16 {
        let kind = self.form.kind(shape);
        let count = u32::from(count.max(1));
        Self::SMOOTHNESS.rev().find(|&s| count * Self::facets(kind, s) <= Self::FACETS).unwrap_or(*Self::SMOOTHNESS.start())
    }

    /// Whether the round-solid detail applies to this look's geometry.
    pub fn is_round(&self, shape: Solid) -> bool {
        !matches!(self.form.kind(shape), PrimitiveKind::Cube | PrimitiveKind::Plane)
    }

    pub(super) fn validate(&self, shape: Solid, count: u8) -> Result<(), String> {
        if !Self::SMOOTHNESS.contains(&self.smoothness) {
            return Err("Choose 8–64 segments for round solids.".into());
        }
        if self.is_round(shape) && self.smoothness > self.max_smoothness(shape, count) {
            return Err(format!("{count} solids can use at most {} segments each.", self.max_smoothness(shape, count)));
        }
        if !Self::TUBE.contains(&self.tube) || !self.stretch.iter().all(|v| Self::STRETCH.contains(v)) || !(0.0..=1.0).contains(&self.variation) {
            return Err("Use ring thickness 0.1–0.9, proportions 0.25–4 and variation 0–1.".into());
        }
        Ok(())
    }

    /// Native Scale of solid `index`, in percent: the proportions times its seeded variation.
    fn scale(&self, index: usize) -> [f64; 3] {
        let swing = |axis: u64| {
            let mut x = ((u64::from(self.seed) << 32) | index as u64) ^ axis.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            x ^= x >> 31;
            (x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
        };
        let v = f64::from(self.variation);
        let whole = 1.0 + 0.6 * v * swing(0);
        std::array::from_fn(|a| 100.0 * f64::from(self.stretch[a]) * whole * (1.0 + 0.35 * v * swing(a as u64 + 1)))
    }
}

/// One solid at one sample, in world (comp) pixels before any group parent.
#[derive(Clone, Copy)]
struct Pose {
    position: Vec3,
    angles: Vec3,
    size: f64,
    color: [f32; 3],
}

/// Where the group parent sits at one sample: the formation origin and its rotation.
#[derive(Clone, Copy)]
struct Pivot {
    origin: Vec3,
    turn: Option<Mat4>,
}

pub(super) fn last_frame(target: &LayerTarget) -> Result<Tick, String> {
    let comp = target.project.comp(target.comp).ok_or("The composition is gone.")?;
    let layer = comp.layer(target.layer).ok_or("The selected layer is gone.")?;
    let step = comp.frame_rate.frame_duration().0;
    if step <= 0 || i128::from(layer.out_point.0) - i128::from(layer.in_point.0) < 2 * i128::from(step) {
        return Err("Select a layer at least two frames long for animated solids.".into());
    }
    Ok(Tick(layer.out_point.0 - step))
}

fn arr(v: Vec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

fn turned(turn: Option<Mat4>, angles: Vec3) -> Vec3 {
    turn.map_or(angles, |m| (m * Mat4::orientation(angles)).orientation_angles())
}

fn rows(layout: &Formation, field: Option<&Field>, preview_pose: Option<usize>) -> Result<Vec<Instance>, String> {
    let Some(i) = preview_pose else { return Ok(layout.keyframes(field)?) };
    if i >= Formation::SAMPLES || !field.is_some_and(Field::uses_time) {
        return Err("Choose a valid pose in an animated Formation.".into());
    }
    Ok(layout.at(field, i as f32 / (Formation::SAMPLES - 1) as f32)?)
}

/// Every solid at every sample, plus the group origin for that sample. Composition space keeps
/// the authored fractions of the shorter side around the composition center. Camera space
/// lets the shared frame place each instance at the chosen distance from the native eye.
fn place(rows: &[Instance], count: usize, samples: usize, size: [f64; 2], camera: Option<&CameraTrack>) -> Result<(Vec<Pose>, Vec<Pivot>), String> {
    let side = size[0].min(size[1]);
    let row_samples = rows.len() / count;
    let mut poses = Vec::with_capacity(samples * count);
    let mut pivots = Vec::with_capacity(samples);
    for s in 0..samples {
        let first = if row_samples == 1 { 0 } else { s } * count;
        let row = rows.get(first..first + count).ok_or("The motion samples are incomplete.")?;
        let Some(track) = camera else {
            let origin = Vec3::from([size[0] * 0.5, size[1] * 0.5, 0.0]);
            pivots.push(Pivot { origin, turn: None });
            for p in row {
                poses.push(Pose {
                    position: origin + Vec3::from(p.center.map(|v| side * f64::from(v))),
                    angles: Vec3::from(p.angles.map(f64::from)),
                    size: side * f64::from(p.size),
                    color: p.color,
                });
            }
            continue;
        };
        let sample = track.frames.get(if track.frames.len() == 1 { 0 } else { s }).ok_or("The camera samples are incomplete.")?;
        let frame = sample.frame();
        let turn = sample.rotation();
        pivots.push(Pivot { origin: sample.aim(track.look.distance), turn: Some(turn) });
        for p in row {
            let placed = frame.place(*p, track.look.distance as f32).map_err(|e| format!("The camera cannot place this formation. {e}"))?;
            let angles = Vec3::from(p.angles.map(f64::from));
            poses.push(Pose {
                position: Vec3::from(placed.center.map(f64::from)),
                angles: if track.look.face { turned(Some(turn), angles) } else { angles },
                size: f64::from(placed.size),
                color: p.color,
            });
        }
    }
    Ok((poses, pivots))
}

fn property<'a>(layer: &'a mut Layer, path: &str) -> Result<&'a mut effectcraft_project::Property, String> {
    layer.props.prop_mut(path).ok_or_else(|| format!("Cannot set the solid property {path}."))
}

/// Keys one placement may write across every generated layer: the motion limit's solids with
/// each of six tracks changing at every sample, plus a group null's position and orientation.
pub const KEY_BUDGET: usize = (Formation::MOTION_LIMIT as usize * 6 + 2) * Formation::SAMPLES;

/// Why this formation cannot move this way, if it cannot: animated rows, or a camera follow that
/// keys every solid instead of one group null, take at most [`Formation::MOTION_LIMIT`] solids.
pub fn motion_refusal(layout: &Formation, animated: bool, follow: bool, group: bool) -> Option<String> {
    let keyed = follow && !group;
    layout.admit_motion(animated || keyed).err().map(|e| {
        if keyed && !animated && layout.count > Formation::MOTION_LIMIT {
            format!("Following the camera keys every solid, which allows at most {} solids. Group them under a 3D null instead.", Formation::MOTION_LIMIT)
        } else {
            e.to_owned()
        }
    })
}

pub(super) fn insert(
    project: &mut Project,
    target: &LayerTarget,
    layout: &Formation,
    field: Option<&Field>,
    preview_pose: Option<usize>,
    solids: SolidLook,
    camera: Option<&CameraTrack>,
) -> Result<Placement, String> {
    let animated = field.is_some_and(Field::uses_time);
    let follow = camera.is_some_and(|c| c.frames.len() > 1);
    if let Some(refusal) = motion_refusal(layout, animated, follow, solids.group) {
        return Err(refusal);
    }
    solids.validate(layout.shape, layout.count)?;
    let comp = project.comp(target.comp).ok_or("The composition is gone.")?.clone();
    if comp.renderer != Renderer::Advanced3D {
        return Err("Choose an Advanced 3D composition for Formation.".into());
    }
    let index = comp.layers.iter().position(|l| l.id == target.layer).ok_or("The selected layer is gone.")?;
    let anchor = comp.layer(target.layer).ok_or("The selected layer is gone.")?;
    let kind = solids.form.kind(layout.shape);
    let size = [f64::from(comp.width), f64::from(comp.height)];
    if size[0].min(size[1]) == 0.0 {
        return Err("The composition has no dimensions.".into());
    }
    let rows = rows(layout, field, preview_pose)?;
    let count = usize::from(layout.count);
    let row_samples = rows.len() / count;
    let camera_samples = camera.map_or(1, |c| c.frames.len());
    let samples = row_samples.max(camera_samples);
    if row_samples == 0 || (row_samples != 1 && row_samples != samples) || (camera_samples != 1 && camera_samples != samples) {
        return Err("The motion and camera samples do not line up.".into());
    }
    let last = if samples > 1 { last_frame(target)? } else { anchor.in_point };
    let (poses, pivots) = place(&rows, count, samples, size, camera)?;

    let mut generated = Vec::with_capacity(count + 1);
    let mut ids = Vec::with_capacity(count + 1);
    let mut keys = 0;
    let mut rig = None;
    if solids.group {
        let name = comp.unique_layer_name("Formation Rig");
        let mut null = build::layer(project, &comp, &name, LayerSource::Null, (comp.width, comp.height), None);
        null.switches.three_d = true;
        null.in_point = anchor.in_point;
        null.out_point = anchor.out_point;
        let start = null.layer_time(null.in_point);
        let end = null.layer_time(last);
        property(&mut null, "transform/anchor")?.value = Param::Vec3([0.0; 3]);
        keys += write_track(property(&mut null, "transform/position")?, start, end, samples, |i| Param::Vec3(arr(pivots[i].origin)));
        keys += write_track(property(&mut null, "transform/orientation")?, start, end, samples, |i| {
            Param::Vec3(pivots[i].turn.map_or([0.0; 3], |m| arr(m.orientation_angles())))
        });
        rig = Some(null.id);
        ids.push(null.id);
        generated.push(null);
    }
    let local = |i: usize, pose: &Pose| -> (Vec3, Vec3) {
        if rig.is_none() {
            return (pose.position, pose.angles);
        }
        let pivot = pivots[i];
        let back = pivot.turn.as_ref().map(inverse);
        let offset = pose.position - pivot.origin;
        (back.map_or(offset, |m| m.apply_vec(offset)), turned(back, pose.angles))
    };

    for index in 0..count {
        let name = format!("Formation {:02} · {}", index + 1, kind.label());
        let mut layer = build::layer(project, &comp, &name, LayerSource::Primitive { kind }, (comp.width, comp.height), None);
        layer.in_point = anchor.in_point;
        layer.out_point = anchor.out_point;
        layer.parent = rig;
        let start = layer.layer_time(layer.in_point);
        let end = layer.layer_time(last);
        let at = |i: usize| poses[i * count + index];
        let mut track = |path: &str, value: &dyn Fn(usize) -> Param| -> Result<(), String> {
            keys += write_track(property(&mut layer, path)?, start, end, samples, value);
            Ok(())
        };
        track("transform/position", &|i| Param::Vec3(arr(local(i, &at(i)).0)))?;
        track("transform/orientation", &|i| Param::Vec3(arr(local(i, &at(i)).1)))?;
        track("materialOptions/baseColor", &|i| {
            let [r, g, b] = at(i).color.map(f64::from);
            Param::Color([r, g, b, 1.0])
        })?;
        match kind {
            PrimitiveKind::Cube => {
                for path in ["geometryOptions/width", "geometryOptions/height", "geometryOptions/depth"] {
                    track(path, &|i| Param::Scalar(at(i).size))?;
                }
            }
            PrimitiveKind::Plane => {
                for path in ["geometryOptions/width", "geometryOptions/height"] {
                    track(path, &|i| Param::Scalar(at(i).size))?;
                }
            }
            PrimitiveKind::Torus => {
                let tube = f64::from(solids.tube);
                track("geometryOptions/radius", &|i| Param::Scalar(at(i).size * 0.5 * (1.0 - tube)))?;
                track("geometryOptions/tubeRadius", &|i| Param::Scalar(at(i).size * 0.5 * tube))?;
            }
            PrimitiveKind::Sphere | PrimitiveKind::Cylinder | PrimitiveKind::Cone => {
                track("geometryOptions/radius", &|i| Param::Scalar(at(i).size * 0.5))?;
                if kind != PrimitiveKind::Sphere {
                    track("geometryOptions/height", &|i| Param::Scalar(at(i).size))?;
                }
            }
        }
        let scale = solids.scale(index);
        if scale != [100.0; 3] {
            property(&mut layer, "transform/scale")?.value = Param::Vec3(scale);
        }
        let mut fixed = |path: &str, v: f64| -> Result<(), String> {
            property(&mut layer, path)?.value = Param::Scalar(v);
            Ok(())
        };
        fixed("materialOptions/metallic", 100.0 * f64::from(layout.metallic))?;
        fixed("materialOptions/roughness", 100.0 * f64::from(layout.roughness))?;
        if solids.is_round(layout.shape) {
            fixed("geometryOptions/segments", f64::from(solids.smoothness))?;
            if matches!(kind, PrimitiveKind::Sphere | PrimitiveKind::Torus) {
                fixed("geometryOptions/rings", f64::from((solids.smoothness / 2).max(4)))?;
            }
        }
        if keys > KEY_BUDGET {
            return Err(format!("This placement would write more than {KEY_BUDGET} keys. Group the solids, turn them with the camera or review fewer solids."));
        }
        ids.push(layer.id);
        generated.push(layer);
    }
    let first_position =
        generated.iter().find(|l| Some(l.id) != rig).and_then(|l| l.props.prop("transform/position")).ok_or("Missing Formation position.")?.uid;
    let layers = &mut project.comp_mut(target.comp).ok_or("The composition is gone.")?.layers;
    layers.extend(generated);
    layers.rotate_range_right(index.., ids.len());
    Ok(Placement { layers: ids, first_position })
}
