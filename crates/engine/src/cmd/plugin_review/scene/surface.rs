use super::*;
use craft_plugin_review::field::surfaces::Surface;
use effectcraft_project::{EmbeddedMesh, Renderer, build};

pub(super) fn describe(t: &LayerTarget, surface: &Surface) -> Result<String, String> {
    surface.validate()?;
    let c = t.project.comp(t.comp).ok_or("Missing composition.")?;
    if c.renderer != Renderer::Advanced3D || c.pixel_aspect != 1.0 {
        return Err("Choose a square-pixel Advanced 3D composition.".into());
    }
    let (name, cells, parameters) = match surface {
        Surface::WaveSheet { cells, cycles, amplitude, phase } => ("Wave sheet", cells, format!("cycles {cycles:?}, amplitude {amplitude}, phase {phase}")),
        Surface::TwistedRibbon { cells, width, twist, phase } => ("Twisted ribbon", cells, format!("width {width}, twist {twist}, phase {phase}")),
    };
    Ok(format!(
        "Composition #{} · {} × {} · Add one centered mesh for the full duration.\n{name} · {} × {} cells · {parameters}",
        t.comp.0, c.width, c.height, cells[0], cells[1]
    ))
}

pub(super) fn stage(t: &LayerTarget, surface: &Surface, stopped: &dyn Fn() -> bool) -> Result<(Project, Vec<Frame>, String), String> {
    describe(t, surface)?;
    let c = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let mesh = surface.mesh(stopped)?;
    let geometry = EmbeddedMesh::new(mesh.vertices, mesh.triangles)?;
    let size = (f64::from(c.width.min(c.height)) * 0.7).max(1.);
    let summary = format!(
        "{} vertices · {} triangles · {:.1} px per unit · sampled wireframe, before camera and lighting",
        geometry.vertices().len(),
        geometry.triangles().len(),
        size
    );
    let [cols, rows] = match surface {
        Surface::WaveSheet { cells, .. } | Surface::TwistedRibbon { cells, .. } => cells.map(usize::from),
    };
    // The SDK returns a row-major grid. Keep every vertex along each displayed contour.
    let mut frames = Vec::new();
    for angle in [-60_f64, -30., 0., 30., 60.] {
        let (s, c) = angle.to_radians().sin_cos();
        let project_point = |x: usize, y: usize| {
            let [u, v, w] = geometry.vertices()[y * (cols + 1) + x].map(f64::from);
            [u * size, (v * c - w * s) * size]
        };
        let mut lines = Vec::new();
        for i in 0..=rows.min(10) {
            if stopped() {
                return Err("Cancelled.".into());
            }
            lines.push((0..=cols).map(|x| project_point(x, i * rows / rows.min(10))).collect());
        }
        for i in 0..=cols.min(10) {
            if stopped() {
                return Err("Cancelled.".into());
            }
            lines.push((0..=rows).map(|y| project_point(i * cols / cols.min(10), y)).collect());
        }
        frames.push(Frame { seconds: t.time.seconds(), lines, particles: vec![], detail: format!("View tilt {angle}° · static mesh") });
    }
    let mut project = (*t.project).clone();
    let source = LayerSource::Mesh { geometry: geometry.into() };
    let mut layer = build::layer(&mut project, c, "Surface", source, (c.width, c.height), None);
    for path in ["geometryOptions/width", "geometryOptions/height", "geometryOptions/depth"] {
        layer.props.prop_mut(path).ok_or("Missing mesh dimensions.")?.value = Value::Scalar(size);
    }
    project.comp_mut(t.comp).ok_or("Missing composition.")?.layers.insert(0, layer);
    Ok((project, frames, summary))
}
