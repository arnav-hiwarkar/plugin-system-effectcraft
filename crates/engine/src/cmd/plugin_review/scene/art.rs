//! Host-only file choice. A package can request placement, never a filename.
use super::{Frame, ItemKind, Layer, LayerSource, LayerTarget, Project, Value};
use craft_plugin_review::art::{self, Affine, Art, Import, Knot, Origin, Subpath};
use effectcraft_geom::Mat3;
use effectcraft_keyframe::ShapePath;
use effectcraft_project::{
    GroupKind, MaskMode,
    build::{self, Ids},
};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone)]
pub(super) enum Transfer {
    Import(PathBuf, Arc<Import>, bool),
    Export(PathBuf),
}

pub(super) fn read(path: &Path) -> Result<Import, String> {
    if !path.is_file() {
        return Err("Choose a regular path file.".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(art::MAX_BYTES as u64 + 1).read_to_end(&mut bytes)).map_err(|_| "Cannot read the selected path file.")?;
    Art::read(&bytes)
}

pub(super) fn save(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = std::fs::File::create_new(path).map_err(|_| "Choose a new writable filename. Existing files are never replaced.")?;
    file.write_all(bytes).and_then(|()| file.sync_all()).map_err(|_| "Export failed. The new file may be incomplete.".into())
}

pub(super) fn layer(t: &LayerTarget) -> Result<&Layer, String> {
    let l = t.project.comp(t.comp).and_then(|c| c.layer(t.layer)).ok_or("Missing layer.")?;
    let square = match l.source.item().and_then(|id| t.project.item(id)).map(|i| &i.kind) {
        Some(ItemKind::Solid(s)) => s.pixel_aspect == 1.,
        Some(ItemKind::Footage(f)) => f.pixel_aspect == 1.,
        Some(ItemKind::Comp(c)) => c.pixel_aspect == 1.,
        _ => matches!(l.source, LayerSource::Shape | LayerSource::Text),
    };
    if t.layers.len() != 1 || !square || l.is_3d() || l.parent.is_some() || l.switches.locked || !l.is_active_at(t.time) || l.props.sub("masks").is_none() {
        return Err("Select one active, unlocked, unparented 2D layer with square pixels and masks.".into());
    }
    if l.transform().is_none_or(|tr| tr.props().any(|p| p.has_expression())) {
        return Err("Use a layer transform without expressions.".into());
    }
    Ok(l)
}

fn affine(m: Mat3) -> Result<Affine, String> {
    let [[a, c, e], [b, d, f], last] = m.0;
    let values = [a, b, c, d, e, f];
    if last != [0., 0., 1.] || (a * d - b * c).abs() < 1e-12 || !values.iter().all(|v| v.abs() <= 1e6) {
        return Err("Use an invertible 2D transform within the path limits.".into());
    }
    Ok(Affine(values))
}

pub(super) fn matrix(t: &LayerTarget) -> Result<Mat3, String> {
    let comp = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let m = effectcraft_render::EvalCtx::new(&t.project, t.comp, comp, t.time).layer_to_comp(layer(t)?).0;
    affine(m)?;
    Ok(m)
}

pub(super) fn selected(t: &LayerTarget, vertices: &[crate::VertexRef], stop: &dyn Fn() -> bool) -> Result<Art, String> {
    let l = layer(t)?;
    let comp = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let masks = l.props.sub("masks").ok_or("Missing masks.")?;
    let mut subpaths = Vec::new();
    let mut count = 0;
    let mut seen = Vec::new();
    for v in vertices {
        if stop() {
            return Err("Cancelled.".into());
        }
        if v.layer != t.layer {
            return Err("Select vertices on only the reviewed layer.".into());
        }
        if seen.contains(&v.mask) {
            continue;
        }
        seen.push(v.mask);
        let g = masks.children.iter().find(|c| c.uid() == v.mask).and_then(|c| c.as_group()).ok_or("Select a vertex of each mask to transfer.")?;
        if !matches!(g.kind, GroupKind::Mask { locked: false, roto_bezier: false, .. }) {
            return Err("Select unlocked manual Bézier masks.".into());
        }
        let p = g.get("path").filter(|p| p.expr.is_none()).ok_or("Use a mask path without expressions.")?;
        let Value::Path(path) = p.value_at(l.layer_time(t.time)) else { return Err("Missing mask path.".into()) };
        let n = path.vertices.len();
        count += n;
        if seen.len() > art::MAX_SUBPATHS
            || count > art::MAX_KNOTS
            || n != path.in_tangents.len()
            || n != path.out_tangents.len()
            || vertices.iter().any(|r| r.mask == v.mask && r.index >= n)
        {
            return Err("Select up to 64 complete masks with at most 2048 knots and matching handles.".into());
        }
        let knots = (0..n).map(|i| Knot::from_relative(path.vertices[i], path.in_tangents[i], path.out_tangents[i])).collect();
        subpaths.push(Subpath { closed: path.closed, knots });
    }
    let art = Art { schema: art::SCHEMA_ID.into(), origin: Origin::EffectCraft, canvas: [comp.width, comp.height], to_canvas: affine(matrix(t)?)?, subpaths };
    art.validate()?;
    Ok(art)
}

pub(super) fn native(path: &Subpath) -> ShapePath {
    let mut shape = ShapePath { closed: path.closed, vertices: vec![], in_tangents: vec![], out_tangents: vec![], feather: vec![] };
    for k in &path.knots {
        let [a, b] = k.tangents();
        shape.vertices.push(k.anchor);
        shape.in_tangents.push(a);
        shape.out_tangents.push(b);
    }
    shape
}

fn outline(path: &Subpath) -> Vec<[f64; 2]> {
    let mut line = vec![path.knots[0].anchor];
    let n = path.knots.len();
    for i in 0..(if path.closed { n } else { n - 1 }) {
        let (a, b) = (path.knots[i], path.knots[(i + 1) % n]);
        for j in 1..=12 {
            let t = j as f64 / 12.;
            let u = 1. - t;
            line.push(std::array::from_fn(|k| {
                u * u * u * a.anchor[k] + 3. * u * u * t * a.out_ctrl[k] + 3. * u * t * t * b.in_ctrl[k] + t * t * t * b.anchor[k]
            }));
        }
    }
    line
}

pub(super) fn stage(scene: &super::Scene, stop: &dyn Fn() -> bool) -> Result<(Project, Vec<Frame>, String, Option<Vec<u8>>), String> {
    let t = &scene.target;
    let comp = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let mut project = (*t.project).clone();
    let (paths, summary, output) = match scene.transfer.as_ref().ok_or("Choose a path transfer first.")? {
        Transfer::Export(_) => {
            let art = selected(t, &scene.vertices, stop)?;
            let bytes = art.write()?;
            let digest = Art::read(&bytes)?;
            (art.mapped(Affine::IDENTITY)?, format!("Static outlines only · {} bytes · {}", bytes.len(), digest.digest()), Some(bytes))
        }
        Transfer::Import(_, input, cycle) => {
            let craft_plugin_review::tool::Command::Art { fit } = scene.offer.tool.command else { return Err("Choose a path tool.".into()) };
            let src = input.art();
            let [x, y] = if fit { [f64::from(comp.width) / f64::from(src.canvas[0]), f64::from(comp.height) / f64::from(src.canvas[1])] } else { [1., 1.] };
            let [a, b, c, d, e, f] = affine(matrix(t)?.inverse().ok_or("Missing inverse.")?)?.0;
            let paths = src.mapped(Affine([a * x, b * x, c * y, d * y, e, f]))?;
            let mut next = project.next_id;
            let masks = project.comp_mut(t.comp).and_then(|c| c.layer_mut(t.layer)).and_then(|l| l.props.sub_mut("masks")).ok_or("Missing masks.")?;
            for p in &paths {
                if stop() {
                    return Err("Cancelled.".into());
                }
                let k = masks.children.len();
                masks
                    .children
                    .push(build::mask(&mut Ids(&mut next), &format!("Mask {}", k + 1), native(p), MaskMode::Add, crate::prefs::mask_color(*cycle, k)).into());
            }
            project.next_id = next;
            let hints = paths.iter().flat_map(|p| &p.knots).filter(|k| k.smooth).count();
            (src.mapped(Affine([x, 0., 0., y, 0., 0.]))?, format!("Append Add masks · {hints} smooth link hints discarded · open paths do not clip"), None)
        }
    };
    let detail = format!(
        "{} outlines · {} closed · {} knots",
        paths.len(),
        paths.iter().filter(|p| p.closed).count(),
        paths.iter().map(|p| p.knots.len()).sum::<usize>()
    );
    let mut lines = vec![vec![[0., 0.], [comp.width as f64, 0.], [comp.width as f64, comp.height as f64], [0., comp.height as f64], [0., 0.]]];
    for path in &paths {
        if stop() {
            return Err("Cancelled.".into());
        }
        lines.push(outline(path));
    }
    Ok((project, vec![Frame { particles: vec![], seconds: t.time.seconds(), lines, detail }], summary, output))
}
