//! Plugin packages through the shared Craft plugin kit (`craft-plugin-review`): one private
//! package per session, imported from a file the user names, checked and described, and compared
//! with a test receipt line. The `plugin.review.*` commands only review: nothing is installed,
//! enabled or run, and every reply says `enabled: false`. EffectCraft keeps no plugin runtime of
//! its own; the retired WebAssembly loader, Plug-in Library and effect helpers have no fallback.
//!
//! Beacon, Drift, Grade and Formation require user consent for one layer. Motion requires
//! consent for the ordered layer selection (1 to [`MOTION_LIMIT`] layers) and for what it
//! animates, chosen before Enable ([`MotionUnits`]): whole layers, where it keys only Position
//! and Opacity on layers where neither has keys or an expression, or the characters or words of
//! one text layer, where it adds one native text animator per unit.
//!
//! 1. Effect ▸ Plugin Package… (`plugin.package.open`) opens the dialog; the user picks a
//!    `.craftplugin` file in the native chooser ([`Session::plugin_review_import_file`]) or
//!    imports the bundled Beacon package explicitly. The package's [`Offer`] shows its id,
//!    digest, version and permission, switched off.
//! 2. Only the dialog's Enable button calls [`Session::plugin_layer_enable`]. The [`Grant`] is
//!    for one [`LayerTarget`]: the project state, active composition, the one selected layer (or
//!    Motion's ordered selection) and the layer selection at that moment. No command enables,
//!    so no agent or script can consent for the user.
//! 3. While enabled, [`Session::plugin_layer_preview`] renders the frame with the light on a
//!    private copy of the project: nothing is recorded or saved, and the only pixels kept are
//!    the grant's own bounded memory buffers (see the `preview` module), gone with the grant. The
//!    original frame renders straight from the granted project, without a copy. Cancel drops the
//!    grant and leaves the project as it was.
//! 4. [`Session::plugin_layer_apply`] checks the grant against the current target (an edit,
//!    undo, redo, selection change or a re-import makes it stale), adds a native effect, native
//!    Formation layers or native Motion keys in one undo step and spends the grant. The result
//!    is then ordinary project data: it keyframes, saves and renders like any other, and a saved
//!    project needs no package.

mod camera;
pub mod card;
pub mod cleanup;
mod formation;
mod holdout;
pub mod inspection;
mod motion;
mod preview;
pub mod scene;
mod timing;
pub mod track;
mod view;
pub use camera::{CameraLook, CameraOffer};
pub use craft_plugin_review::recipe::Solid;
pub use craft_plugin_review::recipe::{MAX_POINTS, StrokePoint};
pub use effectcraft_effects::drift::fit as drift_capacity;
pub use formation::{Budget, Form, KEY_BUDGET, Links, SolidLook, motion_refusal};
pub use holdout::BrushBoard;
pub use motion::{KeyEase, KeySpacing, MOTION_KEYS, MotionKeys, MotionUnits};
pub use view::{FrameSpan, LayerFrame, LightView};

/// The most particles a reviewed Drift may ask for.
pub const DRIFT_LIMIT: usize = craft_plugin_review::recipe::Drift::LIMIT;

/// The most layers one reviewed Motion may key.
pub const MOTION_LIMIT: usize = craft_plugin_review::recipe::Motion::LIMIT;

use std::path::Path;
use std::sync::Arc;

use craft_plugin_review::glow::MAX_PACKAGE_BYTES;
use craft_plugin_review::recipe::{Motion, Timing};
use craft_plugin_review::{Adapter, BoundProgram, reference::Reference};
pub use craft_plugin_review::{
    Control, ControlPoint, Grant, PreviewTask, Settings, Status, color_panel, control_panel, control_widget, easing, easing_panel, library, library_panel,
    preference_panel,
};
#[cfg(not(target_arch = "wasm32"))]
pub use craft_plugin_review::{
    preferences::files::{Files as PresetFiles, Picker as PresetPicker},
    preset_files,
};
use effectcraft_keyframe::{Keyframe, Value as Param, set_key};
use effectcraft_project::build::Ids;
use effectcraft_project::{EmbeddedMesh, ItemId, LayerId, Project, Uid};
use effectcraft_raster::Image;
use effectcraft_render::{Backend, CancellableFootage, ExprHost, FootageSource, RenderOpts, Renderer};
use effectcraft_time::Tick;
use serde_json::{Value, json};

use super::{CommandSpec, always, bad, has_layers, str_p};
use crate::{Result, Session, cmd};

/// The one layer an effect grant is for, as it was when the user enabled the package. Any edit,
/// undo or redo (a different project state), another active composition or another layer
/// selection makes it a different target, so the grant no longer applies.
#[derive(Clone)]
pub struct LayerTarget {
    project: Arc<Project>,
    revision: u64,
    comp: ItemId,
    layer: LayerId,
    /// Every layer the grant is for, in selection order: only `layer` except for Motion.
    layers: Arc<[LayerId]>,
    keys: Arc<[crate::KeyRef]>,
    timeline: bool,
    selection_epoch: u64,
    render_context: preview::RenderContext,
    time: effectcraft_time::Tick,
    camera: Option<camera::CameraSample>,
}

impl PartialEq for LayerTarget {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.project, &other.project)
            && self.revision == other.revision
            && self.comp == other.comp
            && self.layer == other.layer
            && self.layers == other.layers
            && self.keys == other.keys
            && self.timeline == other.timeline
            && self.selection_epoch == other.selection_epoch
            && self.render_context == other.render_context
            && self.time == other.time
            && self.camera == other.camera
    }
}

impl std::fmt::Debug for LayerTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LayerTarget")
            .field("revision", &self.revision)
            .field("comp", &self.comp)
            .field("layer", &self.layer)
            .field("layers", &self.layers)
            .field("camera", &self.camera)
            .finish()
    }
}

impl LayerTarget {
    /// The layer the light goes on.
    pub fn layer(&self) -> LayerId {
        self.layer
    }

    /// Every layer the grant is for, in selection order.
    pub fn layers(&self) -> &[LayerId] {
        &self.layers
    }
}

/// A grant and whether the user also allowed the active camera at Enable. The camera choice is
/// part of the granted target, so turning it on or off later makes the grant stale.
pub struct LayerGrant {
    mesh: Option<Arc<EmbeddedMesh>>,
    inner: Grant<LayerTarget>,
    optics: bool,
    target: LayerTarget,
    /// A camera sample taken since Enable found the bound frame.
    camera_matched: std::sync::atomic::AtomicBool,
    layers: Arc<preview::PreviewLayers>,
    selected_keys: bool,
    motion: Option<MotionUnits>,
}

impl LayerGrant {
    pub fn curve_selection(&self) -> (u64, u64, &[crate::KeyRef]) {
        (self.target.revision, self.target.selection_epoch, &self.target.keys)
    }

    pub fn uses_camera(&self) -> bool {
        self.target.camera.is_some()
    }

    pub fn camera_focal(&self) -> Option<f64> {
        self.target.camera.map(|frame| frame.focal)
    }

    pub fn cancel(&self) {
        self.inner.cancel();
        self.layers.forget();
    }

    /// The layers a Motion grant keys, in selection order. Empty for other operations.
    pub fn motion_layers(&self) -> &[LayerId] {
        match &self.motion {
            Some(_) => &self.target.layers,
            None => &[],
        }
    }

    /// What a Motion grant animates. Whole layers for other operations.
    pub fn motion_units(&self) -> MotionUnits {
        self.motion.unwrap_or(MotionUnits::Layers)
    }
}

/// Bind the displayed offer to the layer and frame being reviewed, before the user clicks Enable.
pub struct Offer {
    mesh: Option<Arc<EmbeddedMesh>>,
    package: craft_plugin_review::Offer,
    target: std::result::Result<LayerTarget, String>,
    camera: Option<std::result::Result<CameraOffer, String>>,
    units: MotionUnits,
}

impl std::ops::Deref for Offer {
    type Target = craft_plugin_review::Offer;

    fn deref(&self) -> &Self::Target {
        &self.package
    }
}

impl Offer {
    pub fn choose_mesh_file(&mut self, path: &Path) -> std::result::Result<(), String> {
        use std::io::Read;
        if !matches!(self.settings, Settings::Formation(_)) {
            return Err("Choose a Formation first.".into());
        }
        if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("obj")) || !path.is_file() {
            return Err("Choose a regular OBJ file.".into());
        }
        let limit = craft_plugin_review::geometry::Mesh::MAX_BYTES as u64;
        let mut bytes = Vec::new();
        std::fs::File::open(path).and_then(|file| file.take(limit + 1).read_to_end(&mut bytes)).map_err(|_| "Could not read the selected OBJ.")?;
        self.choose_mesh(&bytes)
    }

    pub fn choose_mesh(&mut self, bytes: &[u8]) -> std::result::Result<(), String> {
        let Settings::Formation(layout) = self.settings else { return Err("Choose a Formation first.".into()) };
        let parsed = craft_plugin_review::geometry::Mesh::parse(bytes)?;
        let mesh = EmbeddedMesh::new(parsed.vertices, parsed.triangles)?;
        let count = usize::from(layout.count);
        if mesh.triangles().len() * count > SolidLook::FACETS as usize || mesh.vertices().len() * count > 98_304 {
            return Err(format!("For {count} copies choose a mesh within 49,152 total triangles and 98,304 total vertices."));
        }
        self.mesh = Some(Arc::new(mesh));
        Ok(())
    }

    pub fn clear_mesh(&mut self) {
        self.mesh = None;
    }

    pub fn mesh_counts(&self) -> Option<(usize, usize)> {
        self.mesh.as_ref().map(|m| (m.vertices().len(), m.triangles().len()))
    }

    pub fn selected_layers(&self) -> &[LayerId] {
        self.target.as_ref().map_or(&[], LayerTarget::layers)
    }

    pub fn selected_key_count(&self) -> usize {
        self.target.as_ref().map_or(0, |t| t.keys.len())
    }

    pub fn layer_name(&self) -> std::result::Result<&str, &str> {
        let target = self.target.as_ref().map_err(String::as_str)?;
        let layer = target.project.comp(target.comp).and_then(|c| c.layer(target.layer)).ok_or("The layer is gone.")?;
        Ok(&layer.name)
    }

    /// What a Motion offer would animate. Enable grants exactly this.
    pub fn motion_units(&self) -> MotionUnits {
        self.units
    }

    /// How many layers, characters or words a Motion offer would animate, or why it cannot.
    pub fn motion_count(&self) -> std::result::Result<usize, String> {
        let Settings::Motion(m) = self.settings else { return Err("Choose a Motion package.".into()) };
        let target = self.target.as_ref().map_err(Clone::clone)?;
        let comp = target.project.comp(target.comp).ok_or("The composition is gone.")?;
        motion::track_count(comp, &target.layers, &m, self.units)
    }

    /// The names of every layer the offer is bound to, in selection order.
    pub fn layer_names(&self) -> std::result::Result<Vec<&str>, &str> {
        let target = self.target.as_ref().map_err(String::as_str)?;
        let comp = target.project.comp(target.comp).ok_or("The composition is gone.")?;
        target.layers.iter().map(|id| comp.layer(*id).map(|l| l.name.as_str()).ok_or("A layer is gone.")).collect()
    }

    /// The active camera a Formation could be placed against, or why it cannot. None for other
    /// operations. Only the name and layer identity are read before Enable.
    pub fn camera(&self) -> Option<std::result::Result<&CameraOffer, &str>> {
        self.camera.as_ref().map(|c| c.as_ref().map_err(String::as_str))
    }
}

/// The native controls the dialog shows while a grant is held: the package's settings as the
/// user adjusted them, where the light sits (fractions of the layer's width and height) and what
/// happens when the highlight is lost (`hold`: keep the light at its position).
#[derive(Clone, PartialEq)]
pub struct LayerLook {
    pub compare_gpu: bool,
    pub settings: Settings,
    pub light: [f64; 2],
    pub hold: bool,
    pub custom: Vec<f32>,
    /// Preview just the indicated pose over the current frame. Apply always writes the full motion.
    pub preview_pose: Option<usize>,
    /// Which Motion samples become keys and how they interpolate.
    pub keys: MotionKeys,
    /// None keeps the authored, potentially different per-key influences.
    pub curve: Option<easing::Curve>,
    /// Preview another frame of the layer's visible span ([`FrameSpan`] index) instead of the
    /// frame the grant was made at. The playhead stays; Apply ignores it.
    pub preview_frame: Option<u32>,
    /// Formation placement against the active camera, used only by a camera grant.
    pub camera: CameraLook,
    pub solids: SolidLook,
    holdout: Option<Arc<str>>,
}

impl LayerLook {
    pub const GPU_COMPARISON: bool = cfg!(all(feature = "plugin-gpu", not(target_arch = "wasm32")));
    pub const POSES: usize = craft_plugin_review::recipe::Formation::SAMPLES;
    const DEFAULT_LIGHT: [f64; 2] = [0.3, 0.3];

    /// The package's settings with Beacon's default position.
    pub fn new(settings: Settings) -> Self {
        LayerLook {
            settings,
            light: Self::DEFAULT_LIGHT,
            compare_gpu: false,
            hold: false,
            custom: Vec::new(),
            preview_pose: None,
            keys: MotionKeys::default(),
            curve: None,
            preview_frame: None,
            camera: CameraLook::new(effectcraft_geom::default_camera_zoom(1920.0)),
            solids: SolidLook::DEFAULT,
            holdout: None,
        }
    }

    pub fn supports_curve(&self) -> bool {
        matches!(self.settings, Settings::Timing(t) if t.mode == craft_plugin_review::recipe::TimingMode::Ease)
    }

    pub fn from_offer(offer: &Offer) -> Self {
        Self::defaults(offer, None, offer.mesh.as_deref())
    }

    pub fn from_grant(offer: &Offer, grant: &LayerGrant) -> Self {
        Self::defaults(offer, grant.camera_focal(), grant.mesh.as_deref())
    }

    fn defaults(offer: &Offer, focal: Option<f64>, mesh: Option<&EmbeddedMesh>) -> Self {
        let mut look = Self { custom: offer.defaults(), ..Self::new(offer.settings) };
        if let Some(focal) = focal {
            look.camera = CameraLook::new(focal);
        }
        if let Some(craft_plugin_review::recipe::ToolDefaults::Rig { distance_zoom, follow, face, group, segments }) = offer.tool {
            look.solids = SolidLook { group, smoothness: segments, ..SolidLook::DEFAULT };
            if let Some(focal) = focal {
                let distance = (focal * f64::from(distance_zoom)).clamp(CameraLook::NEAREST, CameraLook::FARTHEST);
                look.camera = CameraLook { distance, follow, face };
            }
        }
        if let Settings::Formation(layout) = look.settings {
            if let Some(mesh) = mesh {
                look.solids.form = Form::Mesh(mesh.triangles().len() as u16);
            }
            look.solids.smoothness = look.solids.smoothness.min(look.solids.max_smoothness(layout.shape, layout.count));
            if focal.is_some() && motion_refusal(&layout, false, look.camera.follow, look.solids.group).is_some() {
                look.solids.group = true;
            }
        }
        look
    }
}

/// Beacon's Effect Controls for `look` on a layer of `size` (the kit's normalized streak and ring
/// become percentages, the light's position layer pixels).
fn beacon_params(look: &LayerLook, size: [f64; 2]) -> std::result::Result<[(&'static str, Param); 10], String> {
    let Settings::Beacon { search, threshold, radius, intensity, color, streak, angle_degrees, ring } = look.settings else {
        return Err("Choose a Beacon package.".into());
    };
    look.settings.validate()?;
    if !look.light.into_iter().all(|v| (0.0..=1.0).contains(&v)) {
        return Err("Choose a light position inside the layer.".into());
    }
    Ok([
        ("lightPosition", Param::Vec2([look.light[0] * size[0], look.light[1] * size[1]])),
        ("searchRadius", Param::Scalar(search as f64)),
        ("highlightThreshold", Param::Scalar(f64::from(threshold))),
        ("whenLost", Param::Enum(u32::from(look.hold))),
        ("tint", Param::Color([f64::from(color[0]), f64::from(color[1]), f64::from(color[2]), 1.0])),
        ("intensity", Param::Scalar(f64::from(intensity))),
        ("size", Param::Scalar(f64::from(radius))),
        ("streak", Param::Scalar(f64::from(streak) * 100.0)),
        ("streakAngle", Param::Scalar(f64::from(angle_degrees))),
        ("ring", Param::Scalar(f64::from(ring) * 100.0)),
    ])
}

fn reviewed_controls(reviewed: Settings, look: &LayerLook) -> std::result::Result<(), String> {
    if reviewed.operation() != look.settings.operation() {
        return Err("The controls do not match the reviewed operation.".into());
    }
    if let (Settings::Formation(offered), Settings::Formation(edited)) = (reviewed, look.settings)
        && (offered.count != edited.count || offered.shape != edited.shape)
    {
        return Err("Review the new layer count and shape before placing solids.".into());
    }
    if let (Settings::Motion(offered), Settings::Motion(edited)) = (reviewed, look.settings)
        && offered != edited
    {
        return Err("Motion settings come only from the reviewed package.".into());
    }
    if look.curve.is_some() && (!look.supports_curve() || !matches!(reviewed, Settings::Timing(t) if t.mode == craft_plugin_review::recipe::TimingMode::Ease)) {
        return Err("Enable an Ease package to edit the curve.".into());
    }
    look.settings.validate()
}

/// Whether two samples are the same value, ignoring rounding noise far below a pixel, degree or
/// color step.
fn settled(a: &Param, b: &Param) -> bool {
    let near = |x: &[f64], y: &[f64]| x.iter().zip(y).all(|(x, y)| (x - y).abs() <= 1e-6);
    match (a, b) {
        (Param::Scalar(x), Param::Scalar(y)) => near(&[*x], &[*y]),
        (Param::Vec2(x), Param::Vec2(y)) => near(x, y),
        (Param::Vec3(x), Param::Vec3(y)) => near(x, y),
        (Param::Color(x), Param::Color(y)) => near(x, y),
        _ => a == b,
    }
}

/// Write `count` evenly spaced samples as keys from `start` to `end`, or just the value when
/// every sample settles on the first. Returns the number of keys written.
fn write_track(prop: &mut effectcraft_project::Property, start: Tick, end: Tick, count: usize, sample: impl Fn(usize) -> Param) -> usize {
    prop.value = sample(0);
    if (1..count).all(|i| settled(&sample(i), &prop.value)) {
        return 0;
    }
    let span = i128::from(end.0) - i128::from(start.0);
    prop.keys.reserve_exact(count);
    for i in 0..count {
        let time = Tick((i128::from(start.0) + span * i as i128 / (count - 1) as i128) as i64);
        let mut key = Keyframe::new(time, sample(i));
        key.spatial_auto = false;
        set_key(&mut prop.keys, key);
    }
    count
}

fn add_effect(project: &mut Project, target: &LayerTarget, look: &LayerLook, program: &BoundProgram) -> std::result::Result<Uid, String> {
    let field = program.field();
    let mut lights = None;
    let (effect, motion) = match look.settings {
        Settings::Grade { .. } if program.optics().is_some() => (effectcraft_effects::optics::ID, None),
        Settings::Grade { .. } => ("ec.color.lumetri", None),
        Settings::Drift(p) => (effectcraft_effects::drift::ID, Some(p.motion(field)?)),
        Settings::Beacon { color, radius, streak, ring, .. } => {
            let style = effectcraft_effects::beacon::LightStyle { color, radius, streak, ring };
            let path = if let Some(field) = field {
                let track = style.track(field)?;
                lights = track.styles;
                Some(track.path)
            } else {
                None
            };
            (effectcraft_effects::beacon::ID, path)
        }
        _ => return Err("Choose a layer effect package.".into()),
    };
    let spec = effectcraft_effects::find(effect).ok_or("The requested effect is missing from this build.")?;
    let (size, start, end) = {
        let comp = project.comp(target.comp).ok_or("The composition is gone.")?;
        let layer = comp.layer(target.layer).ok_or("The layer is gone.")?;
        let (first, last) = if motion.is_some() { FrameSpan::motion_bounds(target)? } else { (layer.in_point, layer.in_point) };
        (effectcraft_render::effect_bounds(project, comp, layer).0, layer.layer_time(first), layer.layer_time(last))
    };
    if program.optics().is_some() {
        let layer = project.comp(target.comp).and_then(|c| c.layer(target.layer)).ok_or("The selected layer is gone.")?;
        effectcraft_effects::optics::admit(&project.settings, layer.switches.adjustment, size)?;
    }
    let mut next = project.next_id;
    let layer = super::layer_mut(project, target.comp, target.layer).map_err(|e| e.to_string())?;
    let fx = layer.props.sub_mut("effects").ok_or("This layer cannot hold effects.")?;
    let same = fx.groups().filter(|g| g.match_id == spec.id).count();
    let name = if same == 0 { spec.name.to_string() } else { format!("{} {}", spec.name, same.saturating_add(1)) };
    let mut g = effectcraft_effects::instantiate(spec, &mut Ids(&mut next), &name, size);
    if let Settings::Drift(p) = look.settings {
        let [r, gc, b] = p.color.map(f64::from);
        for (id, value) in [
            ("seed", Param::Scalar(f64::from(p.seed))),
            ("count", Param::Scalar(p.count as f64)),
            ("speed", Param::Scalar(f64::from(p.speed))),
            ("drag", Param::Scalar(f64::from(p.drag))),
            ("tint", Param::Color([r, gc, b, 1.0])),
        ] {
            g.prop_mut(id).ok_or_else(|| format!("Drift is missing control {id}."))?.value = value;
        }
    } else if let Some(stack) = program.optics() {
        let json = serde_json::to_string(stack).map_err(|e| e.to_string())?;
        g.prop_mut("stack").ok_or("Missing optical passes.")?.value = Param::Str(json);
        g.prop_mut("mix").ok_or("Missing optical strength.")?.value = Param::Scalar(f64::from(stack.strength()) * 100.0);
        effectcraft_effects::optics::add_light_controls(&mut g, &mut Ids(&mut next), stack);
    } else if let Settings::Grade { .. } = look.settings {
        let text = program.grade()?.cube();
        g.prop_mut("basicCorrection/inputLut").ok_or("Missing Input LUT.")?.value = Param::Enum(1);
        g.prop_mut("basicCorrection/inputLutFile").ok_or("Missing embedded LUT control.")?.value = Param::Str(text);
    } else {
        if let Some(mask) = &look.holdout {
            g.prop_mut("lightHoldout").ok_or("Missing Beacon holdout control.")?.value = Param::Str(mask.to_string());
        }
        for (id, value) in beacon_params(look, size)? {
            g.prop_mut(id).ok_or_else(|| format!("Beacon is missing control {id}."))?.value = value;
        }
    }
    if let Some(curve) = &motion {
        let mut bake = |id: &str, sample: &dyn Fn(usize) -> Param| -> std::result::Result<(), String> {
            let prop = g.prop_mut(id).ok_or_else(|| format!("Missing animation control {id}."))?;
            write_track(prop, start, end, curve.len(), sample);
            Ok(())
        };
        if let Settings::Drift(_) = look.settings {
            for (channel, id) in ["age", "size", "intensity"].into_iter().enumerate() {
                bake(id, &|i| Param::Scalar(f64::from(curve[i][channel])))?;
            }
        } else if let Settings::Beacon { intensity, .. } = look.settings {
            bake("lightPosition", &|i| {
                Param::Vec2(std::array::from_fn(|c| (f64::from(curve[i][c]) + look.light[c] - LayerLook::DEFAULT_LIGHT[c]).clamp(0.0, 1.0) * size[c]))
            })?;
            bake("intensity", &|i| Param::Scalar(f64::from(intensity * curve[i][2])))?;
            if let Some(styles) = &lights {
                bake("tint", &|i| {
                    let [r, g, b] = styles[i].color.map(f64::from);
                    Param::Color([r, g, b, 1.0])
                })?;
                bake("size", &|i| Param::Scalar(f64::from(styles[i].radius)))?;
                bake("streak", &|i| Param::Scalar(f64::from(styles[i].streak) * 100.0))?;
                bake("ring", &|i| Param::Scalar(f64::from(styles[i].ring) * 100.0))?;
            }
        }
    }
    let uid = g.uid;
    fx.children.push(g.into());
    project.next_id = next;
    Ok(uid)
}

/// The private edit a package frame makes before it renders.
/// It gets the render's footage, which stops reading once the render is stopped, and that stop.
type ProposedFrame = (Option<LightView>, Option<Uid>, Vec<String>);
type FrameEdit =
    fn(&mut Project, &LayerTarget, Tick, Option<&dyn ExprHost>, &dyn FootageSource, &dyn Fn() -> bool) -> std::result::Result<ProposedFrame, String>;

/// What every reply says, so no frontend presents a review as an installation.
const REVIEW_ONLY: &str = "Review only: the package is not installed or enabled, and nothing in it runs.";

impl Session {
    fn review_footage(&self) -> Arc<dyn FootageSource> {
        self.footage.without_prefetch().unwrap_or_else(|| self.footage.clone())
    }

    /// Review a package's bytes. Every attempt replaces the previous review, even when the new
    /// package is invalid.
    pub fn plugin_review_import(&mut self, bytes: &[u8]) -> std::result::Result<Status, String> {
        self.plugin_review.import(bytes)
    }

    /// Compare the reviewed package with one test receipt line (replaces the last comparison).
    pub fn plugin_review_compare(&mut self, line: &str) -> std::result::Result<Status, String> {
        self.plugin_review.compare(line)
    }

    /// The package under review, if any.
    pub fn plugin_review_status(&self) -> Option<Status> {
        self.plugin_review.status()
    }

    /// Forget the package under review.
    pub fn plugin_review_clear(&mut self) {
        self.plugin_review.clear();
    }

    /// Review the package file the user picked in the native chooser. Commands and agents use
    /// `plugin.review.import`, which reads only inside the automation roots. Like every import it
    /// replaces the previous review and invalidates any grant made for it.
    pub fn plugin_review_import_file(&mut self, path: &Path) -> std::result::Result<Status, String> {
        self.plugin_review_clear();
        self.plugin_review.import_file(path)
    }

    pub fn plugin_review_entry(&mut self, entry: &library::Entry) -> std::result::Result<Status, String> {
        self.plugin_review_clear();
        let target = entry.target(library::Host::EffectCraft)?;
        if let Some(reason) = &target.refusal {
            return Err(reason.clone());
        }
        if !matches!(target.route, library::Route::Layer | library::Route::Card | library::Route::Tool) {
            return Err("Choose a layer, card or scene tool package.".into());
        }
        entry.open(&mut self.plugin_review)
    }

    /// Review the Beacon package bundled with this build, as an explicit import like a file.
    pub fn plugin_review_import_bundled_beacon(&mut self) -> std::result::Result<Status, String> {
        self.plugin_review.import(Reference::Beacon.bundled())
    }

    pub fn plugin_review_import_bundled_drift(&mut self) -> std::result::Result<Status, String> {
        self.plugin_review.import(Reference::Drift.bundled())
    }

    pub fn plugin_review_import_bundled_grade(&mut self) -> std::result::Result<Status, String> {
        self.plugin_review.import(Reference::Grade.bundled())
    }

    pub fn plugin_review_import_bundled_formation(&mut self) -> std::result::Result<Status, String> {
        self.plugin_review.import(Reference::Formation.bundled())
    }

    /// Offer only operations with an editable native result. A Motion is offered for whole layers.
    pub fn plugin_layer_offer(&self) -> std::result::Result<Offer, String> {
        self.plugin_motion_offer(MotionUnits::Layers)
    }

    /// Offer the reviewed package, with a Motion bound to animate `units`. Other operations
    /// ignore `units`.
    pub fn plugin_motion_offer(&self, units: MotionUnits) -> std::result::Result<Offer, String> {
        use effectcraft_project::{ColorEngine, ColorSpace, HdrMode};
        let package = self.plugin_review.offer_for(Adapter::EffectLayerV17)?;
        if matches!(package.settings, Settings::Formation(_))
            && self.active_comp().is_none_or(|comp| comp.renderer != effectcraft_project::Renderer::Advanced3D)
        {
            return Err("Choose Advanced 3D in Composition Settings before reviewing Formation.".into());
        }
        let space = &self.project.settings;
        if package.required.optics && (space.color_engine == ColorEngine::Ocio || space.working_space == Some(ColorSpace::Aces2065)) {
            return Err("Optical stacks require a built-in working space other than ACES2065-1.".into());
        }
        if !package.required.optics
            && matches!(package.settings, Settings::Grade { .. })
            && (space.color_engine == ColorEngine::Ocio
                || space.hdr != HdrMode::Clip
                || !matches!(space.working_space, None | Some(ColorSpace::Srgb | ColorSpace::Rec709))
                || (space.working_space.is_some() && space.linearize))
        {
            return Err("Use an SDR composition in sRGB, Rec. 709 or unmanaged RGB for a grade package.".into());
        }
        if let Settings::Formation(layout) = package.settings
            && let Some(refusal) = motion_refusal(&layout, package.required.object_time, false, false)
        {
            return Err(refusal);
        }
        let motion = match package.settings {
            Settings::Motion(m) => Some(m),
            _ => None,
        };
        let units = if motion.is_some() { units } else { MotionUnits::Layers };
        let timing = if let Settings::Timing(t) = package.settings { Some(t) } else { None };
        let target = self.layer_target(motion.as_ref().map(|m| (m, units)), timing).and_then(|target| {
            if package.required.optics {
                let comp = self.project.comp(target.comp).ok_or("Open a composition first.")?;
                let layer = comp.layer(target.layer).ok_or("Select a layer first.")?;
                let size = effectcraft_render::effect_bounds(&self.project, comp, layer).0;
                effectcraft_effects::optics::admit(space, layer.switches.adjustment, size)?;
            }
            if package.required.object_time || motion.is_some() {
                FrameSpan::motion_bounds(&target)?;
            }
            Ok(target)
        });
        let camera = matches!(package.settings, Settings::Formation(_)).then(|| -> std::result::Result<CameraOffer, String> {
            let comp = self.active_comp_id().ok_or("Open a composition first.")?;
            camera::offer(&self.project, comp, self.time())
        });
        Ok(Offer { mesh: None, package, target, camera, units })
    }

    /// The one layer an effect grant would be for now: the single selected layer of the active
    /// composition, when it can hold effects.
    pub fn plugin_layer_target(&self) -> std::result::Result<LayerTarget, String> {
        self.layer_target(None, None)
    }

    /// With `motion`, the whole layer selection in its order, each layer accepted by
    /// [`motion::refusal`] for what it animates; the first one anchors the motion's span.
    /// Otherwise one effect layer.
    fn layer_target(&self, motion: Option<(&Motion, MotionUnits)>, timing: Option<Timing>) -> std::result::Result<LayerTarget, String> {
        let comp = self.active_comp().ok_or("Open a composition first.")?;
        let comp_id = self.active_comp_id().ok_or("Open a composition first.")?;
        let selection = &self.state.selected_layers;
        let keys = if timing.is_some_and(|t| t.mode.keys()) { self.state.selected_keys.as_slice() } else { &[] };
        let layer = match (motion, selection.as_slice(), timing) {
            (_, [first, ..], Some(t)) => {
                timing::admit(comp, selection, keys, t)?;
                *first
            }
            (Some((m, units)), [first, ..], None) => {
                motion::admit(comp, selection, m, units)?;
                *first
            }
            (None, &[layer], None) => layer,
            (_, [], _) => return Err("Select a layer first.".into()),
            (None, _, None) => return Err("Select only one layer.".into()),
        };
        let l = comp.layer(layer).ok_or("The selected layer is gone.")?;
        if l.switches.locked || !l.switches.video || !l.is_active_at(self.time()) {
            return Err(if motion.is_some() {
                "Start the selection with an unlocked layer visible at the current frame."
            } else {
                "Choose an unlocked, visible layer at the current frame."
            }
            .into());
        }
        if motion.is_none() && timing.is_none() && l.effects().is_none() {
            return Err(format!("{} cannot hold effects.", l.name));
        }
        Ok(LayerTarget {
            project: self.project.clone(),
            revision: self.revision,
            comp: comp_id,
            layer,
            layers: selection.as_slice().into(),
            keys: keys.into(),
            timeline: timing.is_some(),
            selection_epoch: self.plugin_selection_epoch,
            render_context: preview::RenderContext::capture(self),
            time: self.time(),
            camera: None,
        })
    }

    fn plugin_grant_target(&self, grant: &LayerGrant) -> std::result::Result<LayerTarget, String> {
        self.plugin_grant_target_at(grant, false).map(|(target, _)| target.clone())
    }

    /// The current target while `grant` holds. A camera grant samples the active camera again
    /// and must find the bound frame. With `settled` that sample is skipped once one taken since
    /// Enable matched: the grant only holds for the very target it was made at (the same project
    /// state, frame, expressions and footage), so the sample's inputs have not changed. Renders,
    /// brushes and Apply always sample.
    fn plugin_grant_target_at<'a>(&self, grant: &'a LayerGrant, settled: bool) -> std::result::Result<(&'a LayerTarget, Settings), String> {
        let target = &grant.target;
        if !Arc::ptr_eq(&self.project, &target.project)
            || self.revision != target.revision
            || self.active_comp_id() != Some(target.comp)
            || self.time() != target.time
            || self.plugin_selection_epoch != target.selection_epoch
            || self.state.selected_layers.as_slice() != target.layers.as_ref()
            || (grant.selected_keys && self.state.selected_keys.as_slice() != target.keys.as_ref())
            || preview::RenderContext::capture(self) != target.render_context
        {
            grant.cancel();
            return Err("The project, frame, selection or rendering inputs changed. Review the current target again.".into());
        }
        let settings = grant.inner.check(&self.plugin_review, target).inspect_err(|_| grant.layers.forget())?;
        if let Some(bound) = target.camera
            && !(settled && grant.camera_matched.load(std::sync::atomic::Ordering::Acquire))
        {
            let frame = camera::sample(&self.project, target.comp, target.time, self.expr.as_deref(), self.review_footage().as_ref())
                .inspect_err(|_| grant.cancel())?;
            if frame != bound {
                grant.cancel();
                return Err("The active camera changed. Review the current camera again.".into());
            }
            grant.camera_matched.store(true, std::sync::atomic::Ordering::Release);
        }
        Ok((target, settings))
    }

    /// Enable the reviewed layer effect for the current target. Only the user's Enable
    /// click in the plugin package dialog calls this; no command does.
    ///
    /// With `camera` the user also allows this Formation to read the active camera shown in the
    /// offer. Only then are the position and zoom evaluated and bound to this grant.
    pub fn plugin_layer_enable(&mut self, offer: &Offer, camera: bool) -> std::result::Result<LayerGrant, String> {
        let motion = match offer.settings {
            Settings::Motion(m) => Some(m),
            _ => None,
        };
        let timing = if let Settings::Timing(t) = offer.settings { Some(t) } else { None };
        if (motion.is_some() || timing.is_some()) && camera {
            return Err("Only Formation packages can be placed against the camera.".into());
        }
        let units = offer.units;
        let mut target = self.layer_target(motion.as_ref().map(|m| (m, units)), timing)?;
        if offer.target.as_ref().map_err(Clone::clone)? != &target {
            return Err("The layer or frame changed. Review the current target again.".into());
        }
        let footage = self.review_footage();
        let inner = self.plugin_review.enable_with(&offer.package, || {
            if camera {
                let reviewed = offer.camera().ok_or("Only Formation packages can be placed against the camera.")??;
                let frame = camera::sample(&self.project, target.comp, target.time, self.expr.as_deref(), footage.as_ref())?;
                if reviewed.camera != frame.camera {
                    return Err("The active camera changed. Review the current camera again.".into());
                }
                target.camera = Some(frame);
            }
            Ok(target.clone())
        })?;
        Ok(LayerGrant {
            mesh: offer.mesh.clone(),
            inner,
            target,
            selected_keys: timing.is_some_and(|t| t.mode.keys()),
            optics: offer.required.optics,
            camera_matched: Default::default(),
            layers: Arc::default(),
            motion: motion.map(|_| units),
        })
    }

    /// The package's settings while `grant` still holds for the current target. The dialog
    /// asks every frame, so a camera grant's matched camera is not evaluated again here.
    pub fn plugin_layer_check(&self, grant: &LayerGrant) -> std::result::Result<Settings, String> {
        self.plugin_grant_target_at(grant, true).map(|(_, settings)| settings)
    }

    /// Camera frames for a Formation: the bound frame, or one per motion sample with Follow.
    fn plugin_camera_track(&self, target: &LayerTarget, look: &LayerLook) -> std::result::Result<Option<camera::CameraTrack>, String> {
        let Some(bound) = target.camera else { return Ok(None) };
        look.camera.validate()?;
        let frames = if look.camera.follow && look.preview_pose.is_none() {
            let bounds = FrameSpan::motion_bounds(target)?;
            camera::follow(target, bound, bounds, self.expr.as_deref(), self.review_footage().as_ref(), &|| false)?
        } else {
            vec![bound]
        };
        Ok(Some(camera::CameraTrack { frames, look: look.camera }))
    }

    /// The current frame with `look` on the granted layer, at most `max_side` pixels on its long
    /// side, rendered from a private copy of the project: no undo step, no shared cache, nothing
    /// saved.
    pub fn plugin_layer_preview(&self, grant: &LayerGrant, look: &LayerLook, max_side: u32) -> std::result::Result<Image, String> {
        self.plugin_layer_job(grant, look, max_side)?(Arc::default()).map(|frame| frame.image)
    }

    /// The frames of the granted layer a preview can inspect ([`LayerLook::preview_frame`]).
    pub fn plugin_layer_frames(&self, grant: &LayerGrant) -> std::result::Result<FrameSpan, String> {
        let (target, _) = self.plugin_grant_target_at(grant, true)?;
        FrameSpan::of(target)
    }

    /// Freeze one private CPU render. Neither the session nor its undo history crosses to the worker.
    pub fn plugin_layer_job(
        &self,
        grant: &LayerGrant,
        look: &LayerLook,
        max_side: u32,
    ) -> std::result::Result<impl FnOnce(Arc<std::sync::atomic::AtomicBool>) -> std::result::Result<LayerFrame, String> + Send + 'static + use<>, String> {
        let target = self.plugin_grant_target(grant)?;
        self.validate_layer_look(grant, &target, look)?;
        let program = grant.inner.program(&self.plugin_review, &target, &look.custom, look.settings)?;
        let camera = match target.camera {
            Some(bound) => {
                look.camera.validate()?;
                Some((bound, look.camera.follow && look.preview_pose.is_none()))
            }
            None => None,
        };
        let mesh = grant.mesh.clone();
        let samples = grant.layers.clone();
        let units = grant.motion_units();
        let owned = look.clone();
        self.plugin_frame_job(
            grant,
            target,
            look,
            max_side,
            Some(
                move |project: &mut Project,
                      target: &LayerTarget,
                      time: Tick,
                      expr: Option<&dyn ExprHost>,
                      footage: &dyn FootageSource,
                      stopped: &dyn Fn() -> bool| {
                    let look = owned;
                    let camera = match camera {
                        Some((bound, false)) => Some(camera::CameraTrack { frames: vec![bound], look: look.camera }),
                        Some((bound, true)) => {
                            let frames = match samples.follow() {
                                Some(frames) => frames,
                                None => {
                                    let frames = camera::follow(target, bound, FrameSpan::motion_bounds(target)?, expr, footage, stopped)?;
                                    samples.keep_follow(&frames, stopped);
                                    frames
                                }
                            };
                            Some(camera::CameraTrack { frames, look: look.camera })
                        }
                        None => None,
                    };
                    let mut proposed = None;
                    let mut report = Vec::new();
                    if let Settings::Formation(layout) = &look.settings {
                        let poses = formation::Poses { field: program.field(), simulation: program.simulation(), pose: look.preview_pose, stopped };
                        report = formation::insert(project, target, layout, &poses, look.solids, camera.as_ref(), mesh.as_ref())?.floor_report;
                    } else if let Settings::Timing(t) = look.settings {
                        let plan = timing::plan(target, t, program.field(), look.curve, stopped)?;
                        plan.apply(project, target)?;
                        report = plan.report;
                    } else if let Settings::Motion(m) = &look.settings {
                        motion::insert(project, target, (m, units), (program.field(), program.simulation()), look.keys, look.preview_pose, stopped)?;
                    } else {
                        proposed = Some(add_effect(project, target, &look, &program)?);
                    }
                    Ok((view::light(project, target, &look, time, expr), proposed, report))
                },
            ),
        )
    }

    /// The same frame as [`Session::plugin_layer_job`] without the package: the comparison side
    /// of the preview, rendered from the granted project itself (it needs no copy) and refused
    /// once the grant is stale.
    pub fn plugin_layer_original_job(
        &self,
        grant: &LayerGrant,
        look: &LayerLook,
        max_side: u32,
    ) -> std::result::Result<impl FnOnce(Arc<std::sync::atomic::AtomicBool>) -> std::result::Result<LayerFrame, String> + Send + 'static + use<>, String> {
        let target = self.plugin_grant_target(grant)?;
        self.plugin_frame_job(grant, target, look, max_side, None::<FrameEdit>)
    }

    /// Freeze one private render of `look`'s frame. With `edit`, the edit runs on a private copy
    /// of the granted project; without it the granted project renders as it is. Either way the
    /// render shares the grant's layer buffers when no other render of the grant holds them. It
    /// stops between stages once the grant is cancelled or `cancel` is raised, and an interrupted
    /// render never returns its frame.
    fn plugin_frame_job<E>(
        &self,
        grant: &LayerGrant,
        target: LayerTarget,
        look: &LayerLook,
        max_side: u32,
        edit: Option<E>,
    ) -> std::result::Result<impl FnOnce(Arc<std::sync::atomic::AtomicBool>) -> std::result::Result<LayerFrame, String> + Send + 'static + use<E>, String>
    where
        E: FnOnce(&mut Project, &LayerTarget, Tick, Option<&dyn ExprHost>, &dyn FootageSource, &dyn Fn() -> bool) -> std::result::Result<ProposedFrame, String>
            + Send
            + 'static,
    {
        let time = FrameSpan::time(&target, look)?;
        let frame = look.preview_frame.or_else(|| FrameSpan::of(&target).ok().and_then(|span| span.enabled_at));
        let compare_gpu = look.compare_gpu && edit.is_some() && grant.optics;
        let cancelled = grant.inner.cancellation();
        let footage = self.footage.clone();
        let expr = self.expr.clone();
        let comp = target.project.comp(target.comp).ok_or("The composition is gone.")?;
        let size = [f64::from(comp.width), f64::from(comp.height)];
        let scale = (f64::from(max_side.clamp(1, 512)) / f64::from(comp.width.max(comp.height).max(1))).min(1.0);
        let opts = self.render_opts(RenderOpts { scale, backend: Backend::Cpu, ..Default::default() });
        let inputs = preview::Inputs::of(&opts, &footage, &self.footage_reloads);
        let layers = grant.layers.clone();
        Ok(move |cancel: Arc<std::sync::atomic::AtomicBool>| {
            let request = cancelled.for_request(cancel.clone())?;
            let stopped = || request.is_cancelled();
            if stopped() {
                return Err("Preview cancelled.".into());
            }
            let footage = footage.without_prefetch().unwrap_or(footage);
            let input = CancellableFootage { inner: footage.as_ref(), cancel: cancel.clone() };
            let (edited, (light, proposed, report)) = match edit {
                Some(edit) => {
                    let mut project = (*target.project).clone();
                    let light = edit(&mut project, &target, time, expr.as_deref(), &input, &stopped)?;
                    (Some(project), light)
                }
                None => (None, (None, None, Vec::new())),
            };
            if stopped() {
                return Err("Preview cancelled.".into());
            }
            let project = edited.as_ref().unwrap_or(&*target.project);
            let lease = layers.lease(inputs, &cancel);
            let refusal = std::sync::OnceLock::new();
            let mut renderer = Renderer::new(project, &input, opts);
            let proposed_refusal = std::sync::OnceLock::new();
            #[cfg(all(feature = "plugin-gpu", not(target_arch = "wasm32")))]
            let comparison = compare_gpu.then(craft_pixel_gpu::Gpu::comparison);
            #[cfg(not(all(feature = "plugin-gpu", not(target_arch = "wasm32"))))]
            let comparison: Option<effectcraft_effects::optics::Comparison> = {
                let _ = compare_gpu;
                None
            };
            renderer.reviewed_effect =
                proposed.map(|uid| effectcraft_render::ReviewedEffect { uid, refusal: &proposed_refusal, comparison: comparison.as_ref() });
            renderer.effect_refusal = Some(&refusal);
            renderer.expr = expr.as_deref();
            if comparison.is_none() {
                renderer.cache = lease.as_ref().and_then(preview::Lease::cache);
            }
            let image = renderer.comp_frame(target.comp, time);
            drop(renderer);
            let refused = refusal.get();
            if (refused.is_some() || cancelled.is_cancelled())
                && let Some(lease) = lease
            {
                lease.forget();
            }
            if cancelled.is_cancelled() || cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err("Preview cancelled.".into());
            }
            if let Some(reason) = proposed_refusal.get() {
                return Err((*reason).into());
            }
            Ok(LayerFrame { image, report, comp: size, frame, light, gpu_report: comparison.map(|c| c.report()) })
        })
    }

    /// Add the reviewed effect with `look` to the granted layer as one undo step and spend `grant`. Refused,
    /// changing nothing, when the grant is stale: the project, composition, selection or the
    /// reviewed package changed since the user enabled it.
    pub fn plugin_layer_apply(&mut self, grant: LayerGrant, look: &LayerLook) -> std::result::Result<Uid, String> {
        let target = self.plugin_grant_target(&grant)?;
        self.validate_layer_look(&grant, &target, look)?;
        let program = grant.inner.program(&self.plugin_review, &target, &look.custom, look.settings)?;
        let look = LayerLook { preview_pose: None, preview_frame: None, ..look.clone() };
        let camera = self.plugin_camera_track(&target, &look)?;
        let units = grant.motion_units();
        grant.inner.finish(&self.plugin_review, &target)?;
        if let Settings::Formation(layout) = &look.settings {
            let label = if camera.is_some() { "Apply Camera Formation" } else { "Apply Formation" };
            return self
                .edit(label, None, |project, state| {
                    let poses = formation::Poses { field: program.field(), simulation: program.simulation(), pose: None, stopped: &|| false };
                    let placement = formation::insert(project, &target, layout, &poses, look.solids, camera.as_ref(), grant.mesh.as_ref())
                        .map_err(crate::EngineError::Other)?;
                    state.selected_layers = placement.layers;
                    state.selected_props.clear();
                    state.selected_keys.clear();
                    Ok(placement.first_position)
                })
                .map_err(|e| e.to_string());
        }
        if let Settings::Timing(t) = look.settings {
            let plan = timing::plan(&target, t, program.field(), look.curve, &|| false)?;
            return self
                .edit(t.mode.label(), None, |project, state| {
                    plan.apply(project, &target).map_err(crate::EngineError::Other)?;
                    if let Some(selection) = plan.selection {
                        state.selected_keys = selection;
                    }
                    Ok(plan.first)
                })
                .map_err(|e| e.to_string());
        }
        if let Settings::Motion(m) = &look.settings {
            let label = if units == MotionUnits::Layers { "Apply Motion" } else { "Apply Text Motion" };
            return self
                .edit(label, None, |project, state| {
                    let keyed = motion::insert(project, &target, (m, units), (program.field(), program.simulation()), look.keys, None, &|| false)
                        .map_err(crate::EngineError::Other)?;
                    let first = keyed.props.first().map(|&(_, uid)| uid).ok_or_else(|| crate::EngineError::Other("Nothing was keyed.".into()))?;
                    state.selected_props = keyed.props;
                    state.selected_keys.clear();
                    Ok(first)
                })
                .map_err(|e| e.to_string());
        }
        let label = match look.settings {
            Settings::Grade { .. } => "Apply Color Grade",
            Settings::Drift(_) => "Apply Drift",
            Settings::Beacon { .. } => "Apply Beacon",
            _ => return Err("Choose a layer effect package.".into()),
        };
        self.edit(label, None, |project, state| {
            let uid = add_effect(project, &target, &look, &program).map_err(crate::EngineError::Other)?;
            state.selected_props = vec![(target.layer, uid)];
            Ok(uid)
        })
        .map_err(|e| e.to_string())
    }
}

fn reply(status: Option<Status>) -> Result<Value> {
    Ok(json!({"status": status, "enabled": false, "note": REVIEW_ONLY}))
}

/// `plugin.review.import {path}`: read one package file (at most the kit's package limit) and
/// review it. A failed read or an invalid package also clears the previous review.
fn import(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "plugin.review.import";
    s.plugin_review_clear();
    let path = str_p(p, "path").ok_or_else(|| bad(C, "missing `path` (a plugin package file)"))?;
    let bytes = s.services.read_file_bounded(path, MAX_PACKAGE_BYTES as u64).map_err(|e| bad(C, format!("cannot read {path}: {e}")))?;
    let status = s.plugin_review_import(&bytes).map_err(|e| bad(C, e))?;
    reply(Some(status))
}

/// `plugin.review.compare {line}`: compare the reviewed package with a test receipt line.
fn compare(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "plugin.review.compare";
    let line = str_p(p, "line").ok_or_else(|| bad(C, "missing `line` (a test receipt line)"))?;
    let status = s.plugin_review_compare(line).map_err(|e| bad(C, e))?;
    reply(Some(status))
}

fn status(s: &mut Session, _: &Value) -> Result<Value> {
    reply(s.plugin_review_status())
}

/// `plugin.review.offer`: what enabling the reviewed operation would grant. Enabling
/// itself is the user's click in Effect ▸ Plugin Package…; no command does it.
fn offer(s: &mut Session, _: &Value) -> Result<Value> {
    if let Ok(offer) = s.plugin_review.tool_offer(library::Host::EffectCraft) {
        if s.private_composition_package() {
            return Ok(json!({
                "status": offer.status,
                "operation": offer.tool.command.name(),
                "permission": offer.tool.command.permission(),
                "enabled": false,
                "note": "Review the active composition in Effect > Plugin Package...",
            }));
        }
        return Ok(json!({
            "status": offer.status,
            "operation": offer.tool.command.name(),
            "permission": offer.tool.command.permission(),
            "layers": match s.scene_offer() {
                Ok(scene) => json!(scene.description),
                Err(reason) => json!({"unavailable": reason}),
            },
            "enabled": false,
            "note": "Review the ordered selection in Effect > Plugin Package...",
        }));
    }
    if let Ok(offer) = s.plugin_review.card_offer() {
        return Ok(json!({
            "status": offer.status,
            "operation": offer.card.schema,
            "field": [offer.card.headline.id, offer.card.badge.id],
            "permission": "Preview the frame and override one published text and checkbox pair on this instance.",
            "layers": match s.card_instance() {
                Ok(instance) => json!([instance.label]),
                Err(reason) => json!({"unavailable": reason}),
            },
            "camera": null,
            "enabled": false,
            "note": "Choose both destinations and enable in Effect > Plugin Package...",
        }));
    }
    let offer = s.plugin_layer_offer().map_err(|e| bad("plugin.review.offer", e))?;
    Ok(json!({
        "status": offer.status,
        "operation": offer.settings.operation().name(),
        "field": offer.field_summary(),
        "permission": offer.permission,
        "layers": match offer.layer_names() {
            Ok(names) => json!(names),
            Err(reason) => json!({"unavailable": reason}),
        },
        "camera": offer.camera().map(|camera| match camera {
            Ok(c) => json!({"name": c.name, "note": "Camera evaluation requires Enable for Selected Layer and Camera."}),
            Err(reason) => json!({"unavailable": reason}),
        }),
        "enabled": false,
        "note": "Only the user can enable a package, for one layer, in Effect > Plugin Package...",
    }))
}

fn clear(s: &mut Session, _: &Value) -> Result<Value> {
    s.plugin_review_clear();
    reply(None)
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            journal: false,
            ..cmd!(
                "plugin.review.import",
                "Review Plugin Package...",
                [],
                None,
                "{path (a plugin package file)} → {status: {id, version, digest, schema, finishes, comparison, enabled: false}, enabled: false, note}: reviews the package only; nothing is installed, enabled or run",
                always,
                import
            )
        },
        CommandSpec {
            journal: false,
            ..cmd!(
                "plugin.review.compare",
                "Compare Plugin Test Receipt",
                [],
                None,
                "{line (one test receipt line)} → {status (comparison: Invalid | Mismatch | Match), enabled: false, note}",
                always,
                compare
            )
        },
        crate::query!("plugin.review.status", "Plugin Review Status", "{} → {status: {...} | null, enabled: false, note}", status),
        crate::query!(
            "plugin.review.offer",
            "Plugin Package Offer",
            "{} → {status, operation, field, permission, layers: [name] (selection order) | {unavailable}, camera: {name, note} | {unavailable} | null, enabled: false, note}: what enabling the reviewed operation would grant; only the user enables it",
            offer
        ),
        cmd!(
            "plugin.package.open",
            "Plugin Package...",
            [],
            None,
            "{}: opens the plugin package dialog (choose a package, review it, enable it for the selected layer, preview, apply)",
            has_layers,
            |s, p| super::frontend(s, "plugin.package.open", p)
        ),
        CommandSpec {
            journal: false,
            ..cmd!("plugin.review.clear", "Clear Plugin Review", [], None, "{} → {status: null, enabled: false, note}", always, clear)
        },
    ]
}
