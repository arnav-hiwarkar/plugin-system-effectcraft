use super::{FrameSpan, LayerTarget, Param, Project, Uid, write_track};
use craft_plugin_review::recipe::{Field, Motion};
use effectcraft_project::{Comp, Layer, LayerId, LayerSource};

/// Keys one Motion may write: Position and Opacity on every layer, changing at every sample.
pub const MOTION_KEYS: usize = Motion::LIMIT * 2 * Motion::SAMPLES;

pub(super) struct Keyed {
    pub layers: Vec<(LayerId, Uid)>,
}

/// Why `layer` cannot take a Motion, if it cannot. Motion adds composition-pixel offsets to
/// Position and multiplies Opacity, so it only writes where nothing else animates them.
pub(super) fn refusal(layer: &Layer, motion: &Motion) -> Option<String> {
    let name = &layer.name;
    if layer.switches.locked || !layer.switches.video {
        return Some(format!("{name} is locked or hidden."));
    }
    if motion.text_only && !matches!(layer.source, LayerSource::Text) {
        return Some(format!("This motion animates text layers only. Deselect {name}."));
    }
    if matches!(layer.source, LayerSource::Camera | LayerSource::Light { .. }) {
        return Some(format!("{name} has no pixels to move."));
    }
    if layer.parent.is_some() {
        return Some(format!("{name} has a parent. Motion offsets are in composition pixels; unparent it first."));
    }
    let Some(transform) = layer.transform() else { return Some(format!("{name} has no transform.")) };
    if transform.get("positionX").is_some() {
        return Some(format!("{name} uses separate Position dimensions."));
    }
    for (id, label) in [("position", "Position"), ("opacity", "Opacity")] {
        let Some(prop) = transform.get(id) else { return Some(format!("{name} has no {label}.")) };
        if !prop.keys.is_empty() {
            return Some(format!("{name} already has {label} keys. Motion never replaces keys."));
        }
        if prop.expr.is_some() {
            return Some(format!("{name} has a {label} expression."));
        }
    }
    None
}

/// The layers a Motion would key, in selection order: 1 to [`Motion::LIMIT`] of them, each
/// accepted by [`refusal`].
pub(super) fn admit(comp: &Comp, selection: &[LayerId], motion: &Motion) -> Result<(), String> {
    if selection.is_empty() {
        return Err("Select the layers to animate, in the order they should start.".into());
    }
    if selection.len() > Motion::LIMIT {
        return Err(format!("Select at most {} layers for Motion ({} selected).", Motion::LIMIT, selection.len()));
    }
    for id in selection {
        let layer = comp.layer(*id).ok_or("A selected layer is gone.")?;
        if let Some(refusal) = refusal(layer, motion) {
            return Err(refusal);
        }
    }
    Ok(())
}

/// The kit's samples for `count` layers, checked before any of them touches a layer.
fn tracks(motion: &Motion, field: Option<&Field>, count: usize) -> Result<Vec<Vec<[f32; 3]>>, String> {
    let tracks = motion.tracks(field, count)?;
    let whole = tracks.len() == count && tracks.iter().all(|t| t.len() == Motion::SAMPLES);
    let sane = tracks.iter().flatten().all(|[x, y, o]| x.is_finite() && y.is_finite() && (0.0..=1.0).contains(o));
    if !whole || !sane {
        return Err("The motion samples are incomplete or out of range.".into());
    }
    Ok(tracks)
}

/// Add the reviewed Motion to the target's layers: Position plus the sample's offset (fractions
/// of the composition, already scaled by travel) and Opacity times its multiplier. The samples
/// span the first selected layer's visible frames; each layer keeps its own layer time. With
/// `pose`, every layer instead holds that one sample unkeyed, for preview only.
pub(super) fn insert(
    project: &mut Project,
    target: &LayerTarget,
    motion: &Motion,
    field: Option<&Field>,
    pose: Option<usize>,
    stopped: &dyn Fn() -> bool,
) -> Result<Keyed, String> {
    if pose.is_some_and(|i| i >= Motion::SAMPLES) {
        return Err("Choose a pose inside the motion.".into());
    }
    let comp = project.comp(target.comp).ok_or("The composition is gone.")?;
    admit(comp, &target.layers, motion)?;
    let size = [f64::from(comp.width), f64::from(comp.height)];
    if size[0].min(size[1]) <= 0.0 {
        return Err("The composition has no dimensions.".into());
    }
    let (first, last) = FrameSpan::motion_bounds(target)?;
    let tracks = tracks(motion, field, target.layers.len())?;
    let mut keys = 0;
    let mut keyed = Vec::with_capacity(target.layers.len());
    for (&id, samples) in target.layers.iter().zip(&tracks) {
        if stopped() {
            return Err("Preview cancelled.".into());
        }
        let layer = super::super::layer_mut(project, target.comp, id).map_err(|e| e.to_string())?;
        let (start, end) = (layer.layer_time(first), layer.layer_time(last));
        let transform = layer.props.sub_mut("transform").ok_or("A selected layer has no transform.")?;
        let position = transform.prop_mut("position").ok_or("A selected layer has no Position.")?;
        let Param::Vec3(base) = position.value else { return Err("A selected layer's Position is not a point.".into()) };
        let at = |i: usize| {
            let [x, y, _] = samples[i];
            Param::Vec3([base[0] + f64::from(x) * size[0], base[1] + f64::from(y) * size[1], base[2]])
        };
        let uid = position.uid;
        match pose {
            Some(i) => position.value = at(i),
            None => keys += write_track(position, start, end, Motion::SAMPLES, at),
        }
        let opacity = transform.prop_mut("opacity").ok_or("A selected layer has no Opacity.")?;
        let Param::Scalar(base) = opacity.value else { return Err("A selected layer's Opacity is not a number.".into()) };
        let fade = |i: usize| Param::Scalar(base * f64::from(samples[i][2]));
        match pose {
            Some(i) => opacity.value = fade(i),
            None => keys += write_track(opacity, start, end, Motion::SAMPLES, fade),
        }
        if keys > MOTION_KEYS {
            return Err(format!("This motion would write more than {MOTION_KEYS} keys."));
        }
        keyed.push((id, uid));
    }
    Ok(Keyed { layers: keyed })
}
