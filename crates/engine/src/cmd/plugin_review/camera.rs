use super::{LayerTarget, Tick};
use craft_plugin_review::recipe::{CameraFrame, Formation};
use effectcraft_geom::{Mat4, Vec3};
use effectcraft_project::{ItemId, LayerId, Project};
use effectcraft_render::three_d::camera::{default_camera, layer_camera, layer_frame};
use effectcraft_render::{EvalCtx, ExprHost, FootageSource};

/// The active camera of a composition at one time, evaluated by the native camera code.
/// It never leaves the editor: the package program sees only its own instance fractions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraSample {
    pub(super) camera: Option<LayerId>,
    eye: [f64; 3],
    right: [f64; 3],
    down: [f64; 3],
    forward: [f64; 3],
    pub(super) focal: f64,
    viewport: [u32; 2],
}

/// The camera an offer would bind, shown before Enable.
#[derive(Clone, Debug)]
pub struct CameraOffer {
    pub name: String,
    pub(super) camera: Option<LayerId>,
}

/// Placement controls while a camera grant is held. `distance` is native world pixels from
/// the eye along the view axis. `follow` samples the camera across the anchor span.
/// `face` turns each solid with the camera so authored angles stay camera-relative.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraLook {
    pub distance: f64,
    pub follow: bool,
    pub face: bool,
}

impl CameraLook {
    pub const NEAREST: f64 = 2.0;
    pub const FARTHEST: f64 = 100_000.0;

    pub fn new(focal: f64) -> Self {
        Self { distance: focal.clamp(Self::NEAREST, Self::FARTHEST), follow: false, face: true }
    }

    pub fn range(focal: f64) -> std::ops::RangeInclusive<f64> {
        (focal * 0.1).clamp(Self::NEAREST, Self::FARTHEST)..=(focal * 20.0).clamp(Self::NEAREST, Self::FARTHEST)
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        if !(Self::NEAREST..=Self::FARTHEST).contains(&self.distance) {
            return Err(format!("Choose a camera distance between {} and {} pixels.", Self::NEAREST, Self::FARTHEST));
        }
        Ok(())
    }
}

/// Camera frames for one placement: one fixed frame or one per motion sample.
pub(super) struct CameraTrack {
    pub frames: Vec<CameraSample>,
    pub look: CameraLook,
}

impl CameraSample {
    pub(super) fn frame(&self) -> CameraFrame {
        let f = |v: [f64; 3]| v.map(|c| c as f32);
        CameraFrame {
            eye: f(self.eye),
            right: f(self.right),
            down: f(self.down),
            forward: f(self.forward),
            focal_px: self.focal as f32,
            viewport: self.viewport,
        }
    }

    /// Camera → world rotation: its columns are right, down and forward.
    pub(super) fn rotation(&self) -> Mat4 {
        let [r, d, f] = [self.right, self.down, self.forward];
        Mat4([[r[0], d[0], f[0], 0.0], [r[1], d[1], f[1], 0.0], [r[2], d[2], f[2], 0.0], [0.0, 0.0, 0.0, 1.0]])
    }

    pub(super) fn eye(&self) -> Vec3 {
        Vec3::from(self.eye)
    }

    pub(super) fn aim(&self, distance: f64) -> Vec3 {
        self.eye() + Vec3::from(self.forward) * distance
    }
}

/// Evaluate the active camera with the native camera code, expressions and parents included,
/// and refuse rigs a pinhole frame cannot represent: a parent that skews or unevenly scales the
/// camera, an orthographic view, or values the shared frame rejects.
pub(super) fn sample(project: &Project, comp_id: ItemId, time: Tick, expr: Option<&dyn ExprHost>, footage: &dyn FootageSource) -> Result<CameraSample, String> {
    let comp = project.comp(comp_id).ok_or("The composition is gone.")?;
    let ctx = EvalCtx { expr, footage: Some(footage), ..EvalCtx::new(project, comp_id, comp, time) };
    let layer = comp.active_camera(time);
    let state = match layer {
        Some(cam) => {
            let (_, forward, down) = layer_frame(&ctx, cam);
            if !(forward.dot(down).abs() <= 1e-4) {
                return Err(format!("{} inherits skew or uneven scale from a parent. Remove that scale or choose another camera.", cam.name));
            }
            layer_camera(&ctx, cam)
        }
        None => default_camera(f64::from(comp.width), f64::from(comp.height)),
    };
    if state.ortho {
        return Err("The active view is orthographic. Choose a perspective camera.".into());
    }
    let arr = |v: Vec3| [v.x, v.y, v.z];
    let sample = CameraSample {
        camera: layer.map(|l| l.id),
        eye: arr(state.eye),
        right: arr(state.right()),
        down: arr(state.down()),
        forward: arr(state.forward()),
        focal: state.zoom,
        viewport: [comp.width, comp.height],
    };
    sample.frame().validate().map_err(|e| format!("The active camera cannot place solids. {e}"))?;
    Ok(sample)
}

/// The active camera's name for the review row.
pub(super) fn offer(project: &Project, comp_id: ItemId, time: Tick) -> Result<CameraOffer, String> {
    let comp = project.comp(comp_id).ok_or("Open a composition first.")?;
    let layer = comp.active_camera(time);
    let name = layer.map_or_else(|| "Default composition camera".into(), |l| l.name.clone());
    Ok(CameraOffer { name, camera: layer.map(|l| l.id) })
}

/// Sample the camera at each motion pose across the anchor span. A different camera layer at
/// any sample is refused: the switch would make the solids jump. Once `stopped` holds, no
/// further sample is taken and none already taken is returned.
pub(super) fn follow(
    target: &LayerTarget,
    bound: CameraSample,
    (first, last): (Tick, Tick),
    expr: Option<&dyn ExprHost>,
    footage: &dyn FootageSource,
    stopped: &dyn Fn() -> bool,
) -> Result<Vec<CameraSample>, String> {
    let span = i128::from(last.0) - i128::from(first.0);
    let n = Formation::SAMPLES;
    let mut frames = Vec::with_capacity(n);
    for i in 0..n {
        let time = Tick((i128::from(first.0) + span * i as i128 / (n - 1) as i128) as i64);
        let sample = sample(&target.project, target.comp, time, expr, footage);
        if stopped() {
            return Err("Preview cancelled.".into());
        }
        let sample = sample?;
        if sample.camera != bound.camera {
            return Err("The active camera changes during the anchor's span. Trim the anchor or keep one camera active.".into());
        }
        frames.push(sample);
    }
    Ok(frames)
}

/// `rotation`'s transpose, the inverse of a rigid rotation.
pub(super) fn inverse(rotation: &Mat4) -> Mat4 {
    let mut m = rotation.transpose();
    m.0[3] = [0.0, 0.0, 0.0, 1.0];
    m
}
