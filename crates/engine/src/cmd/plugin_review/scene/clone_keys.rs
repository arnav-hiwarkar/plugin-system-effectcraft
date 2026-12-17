use super::super::timing;
use super::{Frame, Keyframe, LayerTarget, Project, Tick, Value};
use crate::{KeyRef, commands::prop::layer_shift};
use effectcraft_project::LayerId;
use std::collections::{BTreeMap, HashSet};

struct Plan {
    copies: BTreeMap<(LayerId, u64), Vec<Keyframe>>,
    frames: Vec<Frame>,
    description: String,
}

pub(super) fn describe(t: &LayerTarget, offset: i32) -> Result<String, String> {
    Ok(plan(t, offset, &|| false)?.description)
}

fn plan(t: &LayerTarget, offset: i32, stopped: &dyn Fn() -> bool) -> Result<Plan, String> {
    if offset == 0 || !(-3600..=3600).contains(&offset) {
        return Err("Choose a nonzero offset within 3600 frames.".into());
    }
    if t.keys.is_empty() || t.keys.len() > 4096 || t.layers.is_empty() || t.layers.len() > 32 {
        return Err("Select 1–4096 transform keys on 1–32 layers.".into());
    }
    let comp = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let rate = comp.frame_rate;
    let mut layers = HashSet::new();
    for &id in t.layers.iter() {
        let layer = comp.layer(id).ok_or("Missing selected layer.")?;
        if !layers.insert(id) || layer.switches.locked || !layer.stretch.is_finite() || layer.stretch != layer.effective_stretch() {
            return Err("Choose distinct unlocked layers with valid time stretch.".into());
        }
    }
    let mut copies = BTreeMap::<_, Vec<Keyframe>>::new();
    let mut frames = Vec::new();
    let mut targets = HashSet::new();
    let mut first = Tick::MAX;
    let mut last = Tick::MIN;
    for &k in t.keys.iter() {
        if stopped() {
            return Err("Key preview cancelled.".into());
        }
        if !layers.contains(&k.layer) {
            return Err("Select the layer containing each selected key.".into());
        }
        let layer = comp.layer(k.layer).ok_or("Missing layer.")?;
        let (name, p) = timing::property(comp, k)?;
        let track = copies.entry((k.layer, k.prop)).or_default();
        if track.is_empty()
            && (p.expr.is_some()
                || p.static_only
                || p.keys.len() >= timing::TRACK_LIMIT
                || p.keys.iter().any(|a| a.roving)
                || !p.keys.windows(2).all(|w| w[0].time < w[1].time))
        {
            return Err("Use ordered transform tracks without expressions or roving keys and with room for copies.".into());
        }
        if p.keys.len() + track.len() >= timing::TRACK_LIMIT {
            return Err("Keep each track within 4096 keys including copies.".into());
        }
        let index = p.keys.binary_search_by_key(&k.time, |a| a.time).map_err(|_| "A selected key is missing.")?;
        let source = &p.keys[index];
        let value = timing::describe(&source.value)?;
        if !matches!((name, &source.value), ("position" | "scale", Value::Vec3(_)) | ("rotation" | "opacity", Value::Scalar(_)))
            || source.value.dims() != p.value.dims()
            || source.in_ease.len() > 3
            || source.out_ease.len() > 3
            || source.in_ease.iter().chain(&source.out_ease).any(|e| !e.speed.is_finite() || !e.influence.is_finite())
            || source.spatial_in.iter().chain(&source.spatial_out).any(|v| !v.is_finite())
        {
            return Err("Use finite transform keys with matching dimensions and tangents.".into());
        }
        let from = layer.comp_time(k.time);
        let frame = rate.frame_at(from);
        let dest = frame.checked_add(i64::from(offset)).ok_or("Frame overflow.")?;
        let delta = rate.tick_of(dest) - rate.tick_of(frame);
        let time = timing::plus(k.time, layer_shift(layer, delta))?;
        let to = layer.comp_time(time);
        if to != timing::plus(from, delta)? || rate.frame_at(to) != dest || to < Tick::ZERO || to >= comp.duration || !layer.is_active_at(to) {
            return Err(format!("Frame {dest} must fit exactly inside the layer and composition."));
        }
        if !targets.insert(KeyRef { time, ..k }) || p.keys.binary_search_by_key(&time, |a| a.time).is_ok() {
            return Err(format!("Duplicate selection or occupied destination on {name} at frame {dest}."));
        }
        first = first.min(to);
        last = last.max(to);
        track.push(Keyframe { time, ..source.clone() });
        let detail = format!(
            "{} #{} · {name} #{} · {frame}f → {dest}f · layer ticks {} → {} · {value}{}",
            timing::short_name(&layer.name),
            k.layer.0,
            k.prop,
            k.time.0,
            time.0,
            if source.muted { " · muted" } else { "" }
        );
        frames.push(Frame { particles: vec![], seconds: to.seconds(), lines: vec![vec![[from.seconds(), 0.], [to.seconds(), 0.25]]], detail });
    }
    let mut description = format!(
        "Composition #{} · {} keys · {offset:+} frames · destinations {}–{}f\nKeep original keys and selection.",
        t.comp.0,
        frames.len(),
        rate.frame_at(first),
        rate.frame_at(last)
    );
    for f in &frames {
        description.push('\n');
        description.push_str(&f.detail);
    }
    Ok(Plan { copies, frames, description })
}

pub(super) fn stage(t: &LayerTarget, offset: i32, stopped: &dyn Fn() -> bool) -> Result<(Project, Vec<Frame>, String), String> {
    let Plan { copies, frames, .. } = plan(t, offset, stopped)?;
    let summary = format!("{} copies on {} tracks · time runs left to right · original above, copy below", frames.len(), copies.len());
    let mut project = (*t.project).clone();
    let comp = project.comp_mut(t.comp).ok_or("Missing composition.")?;
    for ((id, uid), keys) in copies {
        if stopped() {
            return Err("Key preview cancelled.".into());
        }
        let p = comp.layer_mut(id).and_then(|l| l.transform_mut()).and_then(|tr| tr.find_mut(uid)).ok_or("Missing transform property.")?;
        p.keys.extend(keys);
        p.keys.sort_unstable_by_key(|k| k.time);
    }
    Ok((project, frames, summary))
}
