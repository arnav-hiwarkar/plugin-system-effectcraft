pub mod saved;
use super::*;
pub use craft_plugin_review::field::surfaces::Surface;
use effectcraft_project::{EmbeddedMesh, Renderer, build};

use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    schema: u8,
    id: String,
    version: [u32; 3],
    digest: String,
    comp: u64,
    layer: u64,
    settings: Surface,
    output: [u8; 32],
}

impl Record {
    fn read(mesh: &EmbeddedMesh) -> Option<Self> {
        let text = mesh.surface_recipe()?;
        if !text.trim_start().starts_with('{') {
            return None;
        }
        serde_json::from_str(text).ok()
    }
}

// Bind the editing hint to the exact native buffers without regenerating a
// surface on open or depending on identical trigonometry across platforms.
fn fingerprint(mesh: &EmbeddedMesh, settings: &Surface) -> Result<[u8; 32], String> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(serde_json::to_vec(settings).map_err(|e| e.to_string())?);
    hash.update((mesh.vertices().len() as u64).to_le_bytes());
    for value in mesh.vertices().iter().flatten() {
        hash.update(value.to_le_bytes());
    }
    for index in mesh.triangles().iter().flatten() {
        hash.update(index.to_le_bytes());
    }
    Ok(hash.finalize().into())
}

fn saved_schema(surface: &Surface) -> u8 {
    match surface {
        Surface::Lathe { .. } => 2,
        Surface::WaveSheet { .. } | Surface::TwistedRibbon { .. } => 1,
    }
}

fn same_shape(a: &Surface, b: &Surface) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

#[derive(Clone)]
struct Upgrade {
    source: craft_plugin_review::library::Entry,
    saved: Record,
    defaults: Surface,
}

#[derive(Clone)]
pub(super) struct Plan {
    pub(super) settings: Surface,
    pub(super) replace: bool,
    upgrade: Option<Box<Upgrade>>,
}

impl Plan {
    pub(super) fn new(t: &LayerTarget, offer: &ToolOffer, default: &Surface) -> Result<Self, String> {
        default.validate()?;
        let c = t.project.comp(t.comp).ok_or("Missing composition.")?;
        if c.renderer != Renderer::Advanced3D || c.pixel_aspect != 1.0 {
            return Err("Choose a square-pixel Advanced 3D composition.".into());
        }
        let mut selected = None;
        for &id in t.layers.iter() {
            let layer = c.layer(id).ok_or("Selection changed. Review again.")?;
            if let LayerSource::Mesh { geometry } = &layer.source {
                if t.layers.len() != 1 || layer.switches.locked || c.layers.iter().filter(|l| l.id == id).count() != 1 {
                    return Err("Select one unlocked surface mesh or deselect all to add a new mesh.".into());
                }
                selected = Some(geometry);
            }
        }
        let Some(mesh) = selected else {
            return Ok(Self { settings: default.clone(), replace: false, upgrade: None });
        };
        let missing = "Missing or unsupported surface settings. Deselect the layer to add a new mesh.";
        let record = Record::read(mesh).ok_or(missing)?;
        if record.schema != saved_schema(&record.settings) || record.comp != t.comp.0 || record.layer != t.layer.0 {
            return Err("Only the original surface layer can be regenerated. Deselect it to add a new mesh.".into());
        }
        if record.id != offer.status.id
            || record.version != offer.status.version
            || record.digest != offer.status.digest
            || !same_shape(&record.settings, default)
        {
            return Err("Choose the original surface package or deselect the mesh to create another.".into());
        }
        // Check once against the immutable project snapshot. The scene grant checks
        // that same snapshot and selection again at preview and commit.
        record.settings.validate()?;
        if record.output != fingerprint(mesh, &record.settings)? {
            return Err("Surface geometry changed. Deselect it to create a separate mesh.".into());
        }
        Ok(Self { settings: record.settings, replace: true, upgrade: None })
    }

    pub(super) fn describe(&self, t: &LayerTarget) -> Result<String, String> {
        let c = t.project.comp(t.comp).ok_or("Missing composition.")?;
        if let Some(upgrade) = &self.upgrade {
            let saved = &upgrade.saved;
            let new = &upgrade.source.descriptor.status;
            let [a, b, d] = saved.version;
            let [x, y, z] = new.version;
            return Ok(format!(
                "{} · Layer #{} · local geometry only\nSaved {a}.{b}.{d} · SHA-256 {}\nSaved settings · {}\nUpgrade {x}.{y}.{z} · SHA-256 {}\nDefaults · {}\nProposed · {}\nUndo restores the saved mesh and package record.",
                saved.id,
                t.layer.0,
                saved.digest,
                parameters(&saved.settings),
                new.digest,
                parameters(&upgrade.defaults),
                parameters(&self.settings)
            ));
        }
        let action = if self.replace {
            format!("Replace only the local geometry of layer #{}.", t.layer.0)
        } else {
            "Add one centered mesh for the full duration.".to_string()
        };
        Ok(format!("Composition #{} · {} × {} · {action}\n{}", t.comp.0, c.width, c.height, parameters(&self.settings)))
    }
}

fn parameters(surface: &Surface) -> String {
    let (name, cells, parameters) = match surface {
        Surface::Lathe { segments, points, phase } => {
            return format!("Lathe · {segments} segments · phase {phase} · radius and height {points:?}");
        }
        Surface::WaveSheet { cells, cycles, amplitude, phase } => ("Wave sheet", cells, format!("cycles {cycles:?}, amplitude {amplitude}, phase {phase}")),
        Surface::TwistedRibbon { cells, width, twist, phase } => ("Twisted ribbon", cells, format!("width {width}, twist {twist}, phase {phase}")),
    };
    format!("{name} · {} × {} cells · {parameters}", cells[0], cells[1])
}

impl Scene {
    pub fn upgrades_surface(&self) -> bool {
        self.surface.as_ref().is_some_and(|plan| plan.upgrade.is_some())
    }

    pub(super) fn check_upgrade_source(&self) -> Result<(), String> {
        if let Some(upgrade) = self.surface.as_ref().and_then(|plan| plan.upgrade.as_ref()) {
            upgrade.source.read()?;
        }
        Ok(())
    }

    pub fn regenerates_surface(&self) -> bool {
        self.surface.as_ref().is_some_and(|plan| plan.replace)
    }

    pub fn surface_settings(&self) -> Option<&Surface> {
        self.surface.as_ref().map(|plan| &plan.settings)
    }

    /// Keep the imported tool intact for SDK approval. Invalid intermediate
    /// grid sizes may be edited, but cannot be enabled or previewed.
    pub fn configure_surface(&mut self, settings: Option<Surface>) -> Result<(), String> {
        let Command::Surface(default) = &self.offer.tool.command else { return Err("Choose a surface package.".into()) };
        let plan = self.surface.as_mut().ok_or("Missing surface review.")?;
        let settings = settings.unwrap_or_else(|| default.clone());
        if !same_shape(&settings, default) {
            return Err("Use the package’s surface type.".into());
        }
        if matches!(&settings, Surface::Lathe { points, .. } if !(2..=Surface::MAX_POINTS).contains(&points.len())) {
            return Err("Use 2–32 profile points.".into());
        }
        plan.settings = settings;
        self.description = plan.describe(&self.target)?;
        plan.settings.validate().map_err(String::from)
    }
}

pub(super) fn stage(t: &LayerTarget, offer: &ToolOffer, plan: &Plan, stopped: &dyn Fn() -> bool) -> Result<(Project, Vec<Frame>, String), String> {
    let surface = &plan.settings;
    let c = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let mesh = surface.mesh(stopped)?;
    let geometry = EmbeddedMesh::new(mesh.vertices, mesh.triangles)?;
    let size = (f64::from(c.width.min(c.height)) * 0.7).max(1.);
    let scale_note = if plan.replace { "local mesh before layer dimensions and animation".to_string() } else { format!("{size:.1} px per unit") };
    let mut summary = format!(
        "{} vertices · {} triangles · {scale_note} · sampled wireframe, before camera and lighting",
        geometry.vertices().len(),
        geometry.triangles().len()
    );
    let mut frames = Vec::new();
    if let Some(upgrade) = &plan.upgrade {
        let Some(LayerSource::Mesh { geometry: original }) = c.layer(t.layer).map(|layer| &layer.source) else { return Err("Missing original mesh.".into()) };
        if fingerprint(original, &upgrade.saved.settings)? != upgrade.saved.output {
            return Err("The saved mesh changed. Keep the edited geometry or create a separate mesh.".into());
        }
        let change =
            if original.vertices() == geometry.vertices() && original.triangles() == geometry.triangles() { "Geometry unchanged" } else { "Geometry changed" };
        summary = format!("{change} · Saved {} vertices · {} triangles\nProposed {summary}", original.vertices().len(), original.triangles().len());
        frames.extend(wireframes(original, &upgrade.saved.settings, size, t.time.seconds(), "Saved · ", stopped)?);
    }
    let prefix = if plan.upgrade.is_some() { "Proposed · " } else { "" };
    frames.extend(wireframes(&geometry, surface, size, t.time.seconds(), prefix, stopped)?);
    let project = replace_geometry(t, offer, plan, geometry, size)?;
    Ok((project, frames, summary))
}

fn wireframes(geometry: &EmbeddedMesh, surface: &Surface, size: f64, seconds: f64, prefix: &str, stopped: &dyn Fn() -> bool) -> Result<Vec<Frame>, String> {
    let [cols, rows] = surface.cells().map(usize::from);
    if rows == 0 || cols == 0 || geometry.vertices().len() != (cols + 1) * (rows + 1) {
        return Err("The mesh no longer matches its saved grid.".into());
    }
    let mut frames = Vec::new();
    for angle in [-60_f64, -30., 0., 30., 60.] {
        let (s, c) = angle.to_radians().sin_cos();
        let project_point = |x: usize, y: usize| {
            let [u, v, w] = geometry.vertices()[y * (cols + 1) + x].map(f64::from);
            [u * size, (v * c - w * s) * size]
        };
        let mut lines = Vec::new();
        let rings = if matches!(surface, Surface::Lathe { .. }) { rows } else { rows.min(10) };
        for i in 0..=rings {
            if stopped() {
                return Err("Cancelled.".into());
            }
            lines.push((0..=cols).map(|x| project_point(x, i * rows / rings)).collect());
        }
        for i in 0..=cols.min(10) {
            if stopped() {
                return Err("Cancelled.".into());
            }
            lines.push((0..=rows).map(|y| project_point(i * cols / cols.min(10), y)).collect());
        }
        frames.push(Frame { seconds, lines, particles: vec![], detail: format!("{prefix}View tilt {angle}° · static mesh") });
    }
    Ok(frames)
}

fn replace_geometry(t: &LayerTarget, offer: &ToolOffer, plan: &Plan, geometry: EmbeddedMesh, size: f64) -> Result<Project, String> {
    let c = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let surface = &plan.settings;
    let mut project = (*t.project).clone();
    let source = LayerSource::Mesh { geometry: geometry.into() };
    let attach = |layer: &mut Layer| -> Result<(), String> {
        let LayerSource::Mesh { geometry } = &mut layer.source else { return Err("Missing mesh.".into()) };
        let record = Record {
            schema: saved_schema(surface),
            id: offer.status.id.clone(),
            version: offer.status.version,
            digest: offer.status.digest.clone(),
            comp: t.comp.0,
            layer: layer.id.0,
            settings: surface.clone(),
            output: fingerprint(geometry, surface)?,
        };
        std::sync::Arc::make_mut(geometry).set_surface_recipe(serde_json::to_string(&record).map_err(|e| e.to_string())?)?;
        Ok(())
    };
    if plan.replace {
        let layer = project.comp_mut(t.comp).and_then(|c| c.layer_mut(t.layer)).ok_or("Missing mesh layer.")?;
        let previous = std::mem::replace(&mut layer.source, source);
        attach(layer)?;
        if previous == layer.source {
            return Err("Change surface settings before regenerating.".into());
        }
        return Ok(project);
    }
    let mut layer = build::layer(&mut project, c, "Surface", source, (c.width, c.height), None);
    attach(&mut layer)?;
    for path in ["geometryOptions/width", "geometryOptions/height", "geometryOptions/depth"] {
        layer.props.prop_mut(path).ok_or("Missing mesh dimensions.")?.value = Value::Scalar(size);
    }
    project.comp_mut(t.comp).ok_or("Missing composition.")?.layers.insert(0, layer);
    Ok(project)
}
