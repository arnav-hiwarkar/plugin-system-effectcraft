//! On two opaque full-frame layers, attenuating the upper premultiplied
//! pixel by (1 - weight) and compositing Normal gives the two-source mix.
//! A translucent or transformed source would break that equivalence.
mod footage;
use super::{AutoOrient, Frame, ItemKind, Keyframe, Layer, LayerSource, LayerTarget, Project, Tick, Value};
use craft_plugin_review::field::frames::{self, Grid, Slot, Wipe};
use effectcraft_color::BlendMode;
use effectcraft_project::{
    Comp, Solid, Switches,
    build::{self, Ids},
};
pub use footage::VerifiedWipe;
pub(super) use footage::{Approvals, stage_files};

const ID: &str = "ec.transition.smoothwipe";
const PAIR: &str = "Select both layers of a two-layer composition. Put the outgoing layer above the incoming layer.";
const PLAIN: &str = "Use two unlocked, visible, composition-sized square-pixel layers with default transforms, switches and Normal blending. Remove masks, effects, styles, proxies and links.";

enum Sources<'a> {
    Solids([&'a Solid; 2]),
    Files([footage::Input<'a>; 2]),
}

struct Pair<'a> {
    comp: &'a Comp,
    top: &'a Layer,
    bottom: &'a Layer,
    sources: Sources<'a>,
    first: i64,
    last: i64,
}

fn source<'a>(t: &'a LayerTarget, comp: &Comp, l: &Layer) -> Result<&'a Solid, String> {
    plain_solid(t, comp, l, 100.)
}

// A wipe needs opaque inputs. A layer blend can preserve static coverage.
pub(super) fn plain_solid<'a>(t: &'a LayerTarget, comp: &Comp, l: &Layer, opacity: f64) -> Result<&'a Solid, String> {
    let LayerSource::Solid { item } = l.source else {
        return Err(PLAIN.into());
    };
    let src = t.project.item(item).ok_or(PLAIN)?;
    let ItemKind::Solid(s) = &src.kind else {
        return Err(PLAIN.into());
    };
    if src.proxy.is_some() || (s.width, s.height) != (comp.width, comp.height) || s.pixel_aspect != 1. {
        return Err(PLAIN.into());
    }
    plain_layer(comp, l, opacity, false)?;
    Ok(s)
}

fn plain_layer(comp: &Comp, l: &Layer, opacity: f64, audio: bool) -> Result<(), String> {
    if l.flow.is_some()
        || l.switches != Switches::default()
        || l.blend_mode != BlendMode::Normal
        || l.preserve_transparency
        || l.track_matte.is_some()
        || l.parent.is_some()
        || l.environment
        || l.environment_background
        || l.stretch != 100.
        || !matches!(l.auto_orient, AutoOrient::Off)
        || !l.props.enabled
        || l.props.children.len() != 4 + usize::from(audio)
    {
        return Err(PLAIN.into());
    }

    // Require the stock layer tree. Compare values, not generated property IDs.
    let center = [f64::from(comp.width) / 2., f64::from(comp.height) / 2.];
    let mut next = 1;
    let mut ids = Ids(&mut next);
    let mut transform = build::transform(&mut ids, center, center);
    transform.get_mut("opacity").ok_or(PLAIN)?.value = Value::Scalar(opacity);
    for expected in [build::masks(&mut ids), build::effects(&mut ids), transform, build::material_options(&mut ids)]
        .into_iter()
        .chain(audio.then(|| build::audio(&mut ids)))
    {
        let group = l.props.sub(&expected.match_id).ok_or(PLAIN)?;
        if !group.enabled
            || group.children.len() != expected.children.len()
            || expected.props().any(|p| group.get(&p.match_id).is_none_or(|v| v.expr.is_some() || !v.keys.is_empty() || v.value != p.value))
        {
            return Err(PLAIN.into());
        }
    }
    Ok(())
}

fn pair(t: &LayerTarget, w: Wipe) -> Result<Pair<'_>, String> {
    w.validate().map_err(|_| "Check slant and softness.")?;
    let comp = t.project.comp(t.comp).ok_or(PAIR)?;
    if comp.layers.len() != 2 || t.layers.len() != 2 || comp.pixel_aspect != 1. || t.project.item(t.comp).is_none_or(|i| i.proxy.is_some()) {
        return Err(PAIR.into());
    }
    let top = &comp.layers[0];
    let bottom = &comp.layers[1];
    if top.id == bottom.id || !t.layers.contains(&top.id) || !t.layers.contains(&bottom.id) {
        return Err(PAIR.into());
    }

    let rate = comp.frame_rate;
    if comp.width == 0
        || comp.height == 0
        || rate.num <= 0
        || rate.den <= 0
        || top.in_point < Tick::ZERO
        || top.in_point > bottom.in_point
        || top.out_point > bottom.out_point
        || top.out_point > comp.duration
        || rate.snap(bottom.in_point) != bottom.in_point
        || rate.snap(top.out_point) != top.out_point
    {
        return Err("Align the overlap to frames. The upper layer must start and end no later than the lower one, inside the composition.".into());
    }
    let first = rate.frame_at(bottom.in_point);
    let last = rate.frame_at(top.out_point).saturating_sub(1);
    if last.saturating_sub(first) < 2 || rate.tick_of(last) <= bottom.in_point {
        return Err("Overlap the layers for at least three frames.".into());
    }
    let sources = match (&top.source, &bottom.source) {
        (LayerSource::Solid { .. }, LayerSource::Solid { .. }) => Sources::Solids([source(t, comp, top)?, source(t, comp, bottom)?]),
        (LayerSource::Footage { .. }, LayerSource::Footage { .. }) => Sources::Files(footage::inputs(t, comp, top, bottom, first, last)?),
        _ => return Err("Choose two solids or two movie/still layers.".into()),
    };
    Ok(Pair { comp, top, bottom, sources, first, last })
}

pub(super) fn describe(t: &LayerTarget, w: Wipe) -> Result<String, String> {
    let p = pair(t, w)?;
    let reads = match &p.sources {
        Sources::Solids(_) => "Read both solid colors.".to_owned(),
        Sources::Files(files) => footage::description(files),
    };
    Ok(format!(
        "Composition #{} · {} × {} · overlap frames {}–{} inclusive (zero-based)\nOutgoing above · {} (#{}) → incoming below · {} (#{})\n{reads} Add Smooth Wipe to the upper layer only, with linear Progress keys from 0 to 100%. Slant {} · softness {} · {}.",
        t.comp.0,
        p.comp.width,
        p.comp.height,
        p.first,
        p.last,
        p.top.name,
        p.top.id.0,
        p.bottom.name,
        p.bottom.id.0,
        w.slant,
        w.softness,
        if w.reverse { "right to left" } else { "left to right" }
    ))
}

pub(super) struct Image {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

pub(super) struct Staged {
    pub project: Project,
    pub frames: Vec<Frame>,
    pub images: Vec<Image>,
    pub summary: String,
}

pub(super) fn stage(t: &LayerTarget, w: Wipe, stop: &dyn Fn() -> bool) -> Result<Staged, String> {
    if stop() {
        return Err("Cancelled.".into());
    }
    let p = pair(t, w)?;
    let [width, height] = [f64::from(p.comp.width), f64::from(p.comp.height)];
    let scale = (288. / width).min(162. / height);
    let size = [width, height].map(|n| (n * scale).round().max(1.) as usize);
    let grid = Grid { width: size[0], height: size[1], masked: false };
    let Sources::Solids(solids) = &p.sources else { return Err("Approve both files first.".into()) };
    let [a, b] = solids.map(|s| {
        let [r, g, b] = s.color;
        vec![[r, g, b, 1.]; size[0] * size[1]]
    });
    let rate = p.comp.frame_rate;
    let start = rate.tick_of(p.first);
    let end = rate.tick_of(p.last);
    let mut frames = Vec::new();
    let mut images = Vec::new();
    let span = p.last - p.first;
    let steps = span.min(8);
    for i in 0..=steps {
        if stop() {
            return Err("Cancelled.".into());
        }
        let index = p.first + ((i128::from(span) * i128::from(i)) / i128::from(steps)) as i64;
        let at = rate.tick_of(index);
        let progress = ((at - start).seconds() / (end - start).seconds()) as f32;
        // Each still has a single immutable source frame, even when slipped.
        let plan = w.plan(grid, 0, 0, progress).map_err(|_| "Invalid wipe preview.")?;
        let inputs = plan
            .reads()
            .iter()
            .map(|&read| {
                let pixels = match read.slot {
                    Slot::Outgoing => a.as_slice(),
                    Slot::Incoming => b.as_slice(),
                    Slot::Shot => return Err("Unexpected wipe input."),
                };
                Ok(frames::Frame { read, pixels })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let result = plan.render(&inputs, None, stop).map_err(|e| format!("Wipe preview: {e:?}"))?;
        let mut rgba = Vec::with_capacity(result.len() * 4);
        for chunk in result.chunks(1024) {
            if stop() {
                return Err("Cancelled.".into());
            }
            for pixel in chunk {
                rgba.extend(pixel.map(|v| (v.clamp(0., 1.) * 255.).round() as u8));
            }
        }
        images.push(Image { size, rgba });
        frames.push(Frame {
            seconds: at.seconds(),
            particles: vec![],
            lines: vec![],
            detail: format!("Frame {index} · {:.2}% progress · {} → {}", progress * 100., p.top.name, p.bottom.name),
        });
    }
    if stop() {
        return Err("Cancelled.".into());
    }
    let project = native(t, w, &p)?;
    let summary = format!("{} samples · authored solid colors before display and project color processing · two editable Progress keys", frames.len());
    Ok(Staged { project, frames, images, summary })
}

fn native(t: &LayerTarget, w: Wipe, p: &Pair<'_>) -> Result<Project, String> {
    let [width, height] = [f64::from(p.comp.width), f64::from(p.comp.height)];
    let start = p.comp.frame_rate.tick_of(p.first);
    let end = p.comp.frame_rate.tick_of(p.last);
    let mut project = (*t.project).clone();
    let spec = effectcraft_effects::find(ID).ok_or("Smooth Wipe is unavailable.")?;
    let mut group = effectcraft_effects::instantiate(spec, &mut Ids(&mut project.next_id), spec.name, [width, height]);
    for (key, value) in [("slant", Value::Scalar(w.slant.into())), ("softness", Value::Scalar(w.softness.into())), ("reverse", Value::Bool(w.reverse))] {
        group.get_mut(key).ok_or("Missing wipe control.")?.value = value;
    }
    group.get_mut("progress").ok_or("Missing Progress.")?.keys =
        vec![Keyframe::new(p.top.layer_time(start), Value::Scalar(0.)), Keyframe::new(p.top.layer_time(end), Value::Scalar(100.))];
    project.comp_mut(t.comp).and_then(|c| c.layer_mut(p.top.id)).and_then(|l| l.props.sub_mut("effects")).ok_or(PLAIN)?.children.push(group.into());
    Ok(project)
}

#[cfg(test)]
mod tests;
