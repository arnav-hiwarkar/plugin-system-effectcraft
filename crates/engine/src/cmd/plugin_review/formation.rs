mod floor;
use super::camera::{CameraTrack, inverse};
use super::{LayerTarget, Param, Project, Uid, write_track};
use craft_plugin_review::recipe::{Field, Formation, Instance, Simulation, Solid};
use effectcraft_geom::{Mat4, Vec3};
use effectcraft_project::{EmbeddedMesh, Layer, LayerId, LayerSource, PrimitiveKind, Renderer, build};

pub(super) struct Placement {
    pub layers: Vec<LayerId>,
    pub first_position: Uid,
    pub floor_report: Vec<String>,
}

/// The native geometry each solid becomes. `Reviewed` keeps the package's solid; the others are
/// editor choices that leave the package program and its reviewed count unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Reviewed,
    Mesh(u16),
    Solid(Solid),
    Ring,
    Card,
}

impl Form {
    pub fn choices(reviewed: Solid) -> impl Iterator<Item = Self> {
        std::iter::once(Self::Reviewed).chain(Solid::ALL.into_iter().filter(move |shape| *shape != reviewed).map(Self::Solid)).chain([Self::Ring, Self::Card])
    }

    pub fn label(self) -> &'static str {
        match self {
            Form::Reviewed => "Package solid",
            Form::Mesh(_) => "Embedded mesh",
            Form::Solid(shape) => self.kind(shape).label(),
            Form::Ring => "Ring",
            Form::Card => "Card",
        }
    }

    fn kind(self, shape: Solid) -> PrimitiveKind {
        let shape = match self {
            Form::Mesh(_) => return PrimitiveKind::Cube,
            Form::Ring => return PrimitiveKind::Torus,
            Form::Card => return PrimitiveKind::Plane,
            Form::Reviewed => shape,
            Form::Solid(other) => other,
        };
        match shape {
            Solid::Cube => PrimitiveKind::Cube,
            Solid::Sphere => PrimitiveKind::Sphere,
            Solid::Cylinder => PrimitiveKind::Cylinder,
            Solid::Cone => PrimitiveKind::Cone,
        }
    }
}

/// Tubes that join the solids in their reviewed order, so a formation reads as one connected
/// path instead of separate pieces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Links {
    None,
    Open,
    Closed,
}

impl Links {
    pub const ALL: [Self; 3] = [Self::None, Self::Open, Self::Closed];

    pub fn label(self) -> &'static str {
        match self {
            Links::None => "No links",
            Links::Open => "Open path",
            Links::Closed => "Closed loop",
        }
    }

    /// Tubes this choice adds for `count` solids. A loop needs at least three solids.
    pub fn count(self, count: u8) -> usize {
        let n = usize::from(count);
        match self {
            Links::None => 0,
            Links::Closed if n >= 3 => n,
            Links::Open | Links::Closed => n.saturating_sub(1),
        }
    }

    /// The solids each tube joins, by index.
    fn pairs(self, count: u8) -> impl Iterator<Item = (usize, usize)> {
        let n = usize::from(count).max(1);
        (0..self.count(count)).map(move |i| (i, (i + 1) % n))
    }
}

/// What a placement costs against its limits: layers it adds, facets of all its round geometry
/// and, at most, the keys it writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub layers: usize,
    pub facets: u32,
    pub keys: usize,
}

/// Native layer choices that do not change the package program: a 3D null parent that carries
/// the whole group, the facet count of round solids, the native geometry, per-axis proportions
/// and a seeded per-solid variation of size and proportion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolidLook {
    pub group: bool,
    pub smoothness: u16,
    pub form: Form,
    pub fit_mesh_collisions: bool,
    pub mesh_floor: bool,
    /// Ring tube thickness as a fraction of the ring's outer radius.
    pub tube: f32,
    /// Width, height and depth proportions, written as the solids' native Scale.
    pub stretch: [f32; 3],
    /// How far each solid's size and proportions vary from the others, 0 for none.
    pub variation: f32,
    pub seed: u16,
    /// Tubes joining the solids in order.
    pub links: Links,
    /// Tube thickness as a fraction of the smaller joined solid's size.
    pub link_width: f32,
}

impl SolidLook {
    pub const SMOOTHNESS: std::ops::RangeInclusive<u16> = 8..=64;
    pub const TUBE: std::ops::RangeInclusive<f32> = 0.1..=0.9;
    pub const STRETCH: std::ops::RangeInclusive<f32> = 0.25..=4.0;
    pub const LINK_WIDTH: std::ops::RangeInclusive<f32> = 0.05..=1.0;
    /// Facets every generated solid may add together: 24 spheres at 64 segments.
    pub const FACETS: u32 = 24 * 64 * 32;
    pub const DEFAULT: Self = Self {
        group: false,
        smoothness: 24,
        form: Form::Reviewed,
        fit_mesh_collisions: false,
        mesh_floor: false,
        tube: 0.35,
        stretch: [1.0; 3],
        variation: 0.0,
        seed: 0,
        links: Links::None,
        link_width: 0.25,
    };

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

    /// Facets `count` solids and their links cost together at `smoothness` segments.
    fn facets_at(&self, shape: Solid, count: u8, smoothness: u16) -> u32 {
        let links = u32::try_from(self.links.count(count)).unwrap_or(u32::MAX);
        let faces = match self.form {
            Form::Mesh(n) => u32::from(n),
            _ => Self::facets(self.form.kind(shape), smoothness),
        };
        u32::from(count.max(1)) * faces + links * Self::facets(PrimitiveKind::Cylinder, smoothness)
    }

    /// The most segments `count` solids of this look's geometry and their links can use within
    /// [`Self::FACETS`].
    pub fn max_smoothness(&self, shape: Solid, count: u8) -> u16 {
        Self::SMOOTHNESS.rev().find(|&s| self.facets_at(shape, count, s) <= Self::FACETS).unwrap_or(*Self::SMOOTHNESS.start())
    }

    /// Whether the round-solid detail applies to this look's geometry.
    pub fn is_round(&self, shape: Solid) -> bool {
        !matches!(self.form.kind(shape), PrimitiveKind::Cube | PrimitiveKind::Plane)
    }

    /// Whether any generated geometry, solid or link, has round segments.
    pub fn uses_segments(&self, shape: Solid, count: u8) -> bool {
        self.is_round(shape) || self.links.count(count) > 0
    }

    /// The cost of placing `count` solids of `shape` with this look. `animated` is a package
    /// with object time; `follow` samples a moving camera. Keys are an upper bound: tracks that
    /// never change are written as plain values.
    pub fn budget(&self, shape: Solid, count: u8, animated: bool, follow: bool) -> Budget {
        let solids = usize::from(count);
        let links = self.links.count(count);
        let keyed = animated || (follow && !self.group);
        let tracks = if keyed { solids * 6 + links * 5 } else { 0 } + if self.group && (animated || follow) { 2 } else { 0 };
        Budget {
            layers: solids + links + usize::from(self.group),
            facets: self.facets_at(shape, count, if self.uses_segments(shape, count) { self.smoothness } else { *Self::SMOOTHNESS.start() }),
            keys: tracks * Formation::SAMPLES,
        }
    }

    pub(super) fn validate(&self, shape: Solid, count: u8) -> Result<(), String> {
        if !Self::SMOOTHNESS.contains(&self.smoothness) {
            return Err("Choose 8–64 segments for round solids.".into());
        }
        if self.uses_segments(shape, count) && self.smoothness > self.max_smoothness(shape, count) {
            return Err(format!("{count} solids and their links can use at most {} segments each.", self.max_smoothness(shape, count)));
        }
        if self.facets_at(shape, count, self.smoothness) > Self::FACETS {
            return Err("Too many facets. Remove links or choose a simpler mesh.".into());
        }
        if !Self::TUBE.contains(&self.tube)
            || !self.stretch.iter().all(|v| Self::STRETCH.contains(v))
            || !(0.0..=1.0).contains(&self.variation)
            || !Self::LINK_WIDTH.contains(&self.link_width)
        {
            return Err("Use ring thickness 0.1–0.9, proportions 0.25–4, variation 0–1 and link thickness 0.05–1.".into());
        }
        Ok(())
    }

    fn collision_scales(&self, mesh: &EmbeddedMesh, count: usize, stopped: &dyn Fn() -> bool) -> Result<Vec<f32>, String> {
        let mut diameters = Vec::with_capacity(count);
        for index in 0..count {
            let [sx, sy, sz] = self.scale(index).map(|v| v / 100.0);
            let mut radius_squared = 0.0_f64;
            for chunk in mesh.vertices().chunks(256) {
                if stopped() {
                    return Err("Preview cancelled.".into());
                }
                for &[x, y, z] in chunk {
                    let (x, y, z) = (f64::from(x) * sx, f64::from(y) * sy, f64::from(z) * sz);
                    radius_squared = radius_squared.max(x * x + y * y + z * z);
                }
            }
            let diameter = (2.0 * radius_squared.sqrt()) as f32;
            if self.variation == 0.0 {
                diameters.resize(count, diameter);
                break;
            }
            diameters.push(diameter);
        }
        Ok(diameters)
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

fn arr(v: Vec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

fn turned(turn: Option<Mat4>, angles: Vec3) -> Vec3 {
    turn.map_or(angles, |m| (m * Mat4::orientation(angles)).orientation_angles())
}

/// The Orientation that turns a cylinder's height axis (+Y) along `along`.
fn along_angles(along: Vec3) -> Vec3 {
    let length = along.length();
    if !length.is_finite() || length < 1e-9 {
        return Vec3::from([0.0; 3]);
    }
    let y = along / length;
    let helper = if y.z.abs() < 0.9 { Vec3::from([0.0, 0.0, 1.0]) } else { Vec3::from([1.0, 0.0, 0.0]) };
    let x = y.cross(helper).normalize();
    let z = x.cross(y);
    Mat4([[x.x, y.x, z.x, 0.0], [x.y, y.y, z.y, 0.0], [x.z, y.z, z.z, 0.0], [0.0, 0.0, 0.0, 1.0]]).orientation_angles()
}

/// `angles` moved by whole turns to the nearest of `previous`, so keys between neighbouring
/// samples turn the short way.
fn unwrapped(previous: Vec3, angles: Vec3) -> Vec3 {
    let near = |p: f64, a: f64| a + 360.0 * ((p - a) / 360.0).round();
    Vec3::from([near(previous.x, angles.x), near(previous.y, angles.y), near(previous.z, angles.z)])
}

/// Every link tube at every sample: centred between its two solids, turned along the line
/// between them, `size` its radius, paired with its length.
fn link_poses(poses: &[Pose], count: usize, samples: usize, solids: &SolidLook, solid_count: u8) -> Vec<(Pose, f64)> {
    let pairs: Vec<_> = solids.links.pairs(solid_count).collect();
    let mut out: Vec<(Pose, f64)> = Vec::with_capacity(samples * pairs.len());
    for s in 0..samples {
        for &(a, b) in &pairs {
            let (pa, pb) = (poses[s * count + a], poses[s * count + b]);
            let along = pb.position - pa.position;
            let angles = along_angles(along);
            let color = std::array::from_fn(|c| 0.5 * (pa.color[c] + pb.color[c]));
            let radius = 0.5 * f64::from(solids.link_width) * pa.size.min(pb.size);
            out.push((Pose { position: pa.position + along * 0.5, angles, size: radius, color }, along.length()));
        }
    }
    out
}

/// Where a placement's rows come from: the reviewed program, its optional physics and the one
/// pose a preview inspects. `stopped` ends a simulation the preview no longer needs.
pub(super) struct Poses<'a> {
    pub field: Option<&'a Field>,
    pub simulation: Option<Simulation>,
    pub pose: Option<usize>,
    pub stopped: &'a dyn Fn() -> bool,
}

impl Poses<'_> {
    fn animated(&self) -> bool {
        self.field.is_some_and(Field::uses_time) || self.simulation.is_some()
    }
}

/// The reviewed rows: the package's poses, or with physics the shared simulation over the same
/// samples. A pose preview keeps one sample's row; a simulated pose still runs the simulation
/// from its start, so it shows the same row Apply writes.
fn rows(layout: &Formation, poses: &Poses, scales: Option<&[f32]>, mesh_floor: Option<(&EmbeddedMesh, &SolidLook)>) -> Result<Vec<Instance>, String> {
    let Poses { field, simulation, pose: preview_pose, stopped } = *poses;
    let count = usize::from(layout.count);
    if let Some(simulation) = simulation {
        let mut rows = if let Some((mesh, look)) = mesh_floor {
            simulation.poses_with_floor_support(
                layout,
                field,
                scales,
                |index, body| floor::support(mesh, look, index, Vec3::from(body.angles.map(f64::from)), Vec3::from([0.0, 1.0, 0.0]), stopped),
                stopped,
            )?
        } else if let Some(scales) = scales {
            simulation.poses_with_scales(layout, field, scales, stopped)?
        } else {
            simulation.poses(layout, field, stopped)?
        };
        if rows.len() != Formation::SAMPLES * count {
            return Err("The simulated poses are incomplete.".into());
        }
        let Some(i) = preview_pose else { return Ok(rows) };
        if i >= Formation::SAMPLES {
            return Err("Choose a valid pose in an animated Formation.".into());
        }
        rows.truncate((i + 1) * count);
        return Ok(rows.split_off(i * count));
    }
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
    poses: &Poses,
    solids: SolidLook,
    camera: Option<&CameraTrack>,
    mesh: Option<&std::sync::Arc<effectcraft_project::EmbeddedMesh>>,
) -> Result<Placement, String> {
    let stopped = poses.stopped;
    let animated = poses.animated();
    let follow = camera.is_some_and(|c| c.frames.len() > 1);
    if let Some(refusal) = motion_refusal(layout, animated, follow, solids.group) {
        return Err(refusal);
    }
    solids.validate(layout.shape, layout.count)?;
    let budget = solids.budget(layout.shape, layout.count, animated, follow);
    if budget.keys > KEY_BUDGET {
        return Err(format!(
            "Links on {} moving solids could write up to {} keys, over the {KEY_BUDGET}-key limit. Choose no links or review fewer solids.",
            layout.count, budget.keys
        ));
    }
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
    let count = usize::from(layout.count);
    let scales = if solids.fit_mesh_collisions {
        let mesh = mesh.filter(|_| poses.simulation.is_some()).ok_or("Collision fitting needs a reviewed OBJ and Formation physics.")?;
        Some(solids.collision_scales(mesh, count, stopped)?)
    } else {
        None
    };
    let mesh_floor = if solids.mesh_floor {
        let mesh = mesh.filter(|_| poses.simulation.is_some()).ok_or("Mesh floor contact needs a reviewed OBJ and Formation physics.")?;
        // A common rotation of geometry and floor preserves the support projection.
        // A world-aligned solid under a moving camera would need time-varying support.
        if camera.is_some_and(|track| !track.look.face) {
            return Err("Enable Turn solids with the camera or disable mesh floor contact.".into());
        }
        Some((mesh.as_ref(), &solids))
    } else {
        None
    };
    let rows = rows(layout, poses, scales.as_deref(), mesh_floor)?;
    let row_samples = rows.len() / count;
    let camera_samples = camera.map_or(1, |c| c.frames.len());
    let samples = row_samples.max(camera_samples);
    if row_samples == 0 || (row_samples != 1 && row_samples != samples) || (camera_samples != 1 && camera_samples != samples) {
        return Err("The motion and camera samples do not line up.".into());
    }
    let (first, last) = if samples > 1 { super::FrameSpan::motion_bounds(target)? } else { (anchor.in_point, anchor.in_point) };
    let sample = poses.pose.zip(poses.simulation);
    let (poses, pivots) = place(&rows, count, samples, size, camera)?;
    let floor_report = if let (Some((sample, simulation)), Some(mesh)) = (sample, mesh) {
        let down = Vec3::from([0.0, 1.0, 0.0]);
        let inspection = floor::Inspection {
            mesh,
            look: &solids,
            simulation,
            scales: scales.as_deref(),
            down: pivots[0].turn.map_or(down, |turn| turn.apply_vec(down)),
            side: size[0].min(size[1]),
        };
        inspection.report(sample, &rows, &poses, stopped)?
    } else {
        Vec::new()
    };

    let links = link_poses(&poses, count, samples, &solids, layout.count);
    let link_count = solids.links.count(layout.count);
    let mut generated = Vec::with_capacity(budget.layers);
    let mut ids = Vec::with_capacity(budget.layers);
    let mut keys = 0;
    let mut rig = None;
    if solids.group {
        let name = comp.unique_layer_name("Formation Rig");
        let mut null = build::layer(project, &comp, &name, LayerSource::Null, (comp.width, comp.height), None);
        null.switches.three_d = true;
        null.in_point = anchor.in_point;
        null.out_point = anchor.out_point;
        let start = null.layer_time(first);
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

    let mut placed = Vec::with_capacity(samples);
    for index in 0..count {
        if stopped() {
            return Err("Preview cancelled.".into());
        }
        let (label, source) = match mesh {
            Some(geometry) => ("Mesh", LayerSource::Mesh { geometry: geometry.clone() }),
            None => (kind.label(), LayerSource::Primitive { kind }),
        };
        let name = format!("Formation {:02} · {}", index + 1, label);
        let mut layer = build::layer(project, &comp, &name, source, (comp.width, comp.height), None);
        layer.in_point = anchor.in_point;
        layer.out_point = anchor.out_point;
        layer.parent = rig;
        let start = layer.layer_time(first);
        let end = layer.layer_time(last);
        let at = |i: usize| poses[i * count + index];
        let mut track = |path: &str, value: &dyn Fn(usize) -> Param| -> Result<(), String> {
            keys += write_track(property(&mut layer, path)?, start, end, samples, value);
            Ok(())
        };
        placed.clear();
        placed.extend((0..samples).map(|i| local(i, &at(i))));
        track("transform/position", &|i| Param::Vec3(arr(placed[i].0)))?;
        track("transform/orientation", &|i| Param::Vec3(arr(placed[i].1)))?;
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
    for index in 0..link_count {
        if stopped() {
            return Err("Preview cancelled.".into());
        }
        let name = format!("Formation Link {:02}", index + 1);
        let mut layer = build::layer(project, &comp, &name, LayerSource::Primitive { kind: PrimitiveKind::Cylinder }, (comp.width, comp.height), None);
        layer.in_point = anchor.in_point;
        layer.out_point = anchor.out_point;
        layer.parent = rig;
        let start = layer.layer_time(first);
        let end = layer.layer_time(last);
        let at = |i: usize| links[i * link_count + index];
        placed.clear();
        placed.extend((0..samples).map(|i| local(i, &at(i).0)));
        for i in 1..placed.len() {
            placed[i].1 = unwrapped(placed[i - 1].1, placed[i].1);
        }
        let mut track = |path: &str, value: &dyn Fn(usize) -> Param| -> Result<(), String> {
            keys += write_track(property(&mut layer, path)?, start, end, samples, value);
            Ok(())
        };
        track("transform/position", &|i| Param::Vec3(arr(placed[i].0)))?;
        track("transform/orientation", &|i| Param::Vec3(arr(placed[i].1)))?;
        track("materialOptions/baseColor", &|i| {
            let [r, g, b] = at(i).0.color.map(f64::from);
            Param::Color([r, g, b, 1.0])
        })?;
        track("geometryOptions/radius", &|i| Param::Scalar(at(i).0.size))?;
        track("geometryOptions/height", &|i| Param::Scalar(at(i).1))?;
        let mut fixed = |path: &str, v: f64| -> Result<(), String> {
            property(&mut layer, path)?.value = Param::Scalar(v);
            Ok(())
        };
        fixed("materialOptions/metallic", 100.0 * f64::from(layout.metallic))?;
        fixed("materialOptions/roughness", 100.0 * f64::from(layout.roughness))?;
        fixed("geometryOptions/segments", f64::from(solids.smoothness))?;
        if keys > KEY_BUDGET {
            return Err(format!("This placement would write more than {KEY_BUDGET} keys. Choose no links, group the solids or review fewer solids."));
        }
        ids.push(layer.id);
        generated.push(layer);
    }
    let first_position =
        generated.iter().find(|l| Some(l.id) != rig).and_then(|l| l.props.prop("transform/position")).ok_or("Missing Formation position.")?.uid;
    let layers = &mut project.comp_mut(target.comp).ok_or("The composition is gone.")?.layers;
    layers.extend(generated);
    layers.rotate_range_right(index.., ids.len());
    Ok(Placement { layers: ids, first_position, floor_report })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formation_mesh_fit_uses_actual_vertices_and_each_native_scale() {
        let diamond = EmbeddedMesh::new(vec![[-0.5, 0.0, 0.0], [0.0, 0.0, -0.5], [0.5, 0.0, 0.0], [0.0, 0.0, 0.5]], vec![[0, 1, 2], [0, 2, 3]]).unwrap();
        let look = SolidLook { stretch: [1.0, 4.0, 2.0], variation: 0.75, seed: 31, ..SolidLook::DEFAULT };
        let scales = look.collision_scales(&diamond, 4, &|| false).unwrap();
        assert!(scales.windows(2).any(|w| w[0] != w[1]));
        for (i, diameter) in scales.into_iter().enumerate() {
            let [x, _, z] = look.scale(i);
            assert!((f64::from(diameter) - x.max(z) / 100.0).abs() < 1e-6);
        }
        let calls = std::cell::Cell::new(0);
        assert!(
            look.collision_scales(&diamond, 4, &|| {
                calls.set(calls.get() + 1);
                calls.get() > 1
            })
            .is_err()
        );
    }
}
