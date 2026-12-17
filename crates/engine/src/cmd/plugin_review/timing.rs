//! Scoped timing edits. Build a complete plan against the immutable grant before
//! changing even a private copy. The same path runs on preview and adoption.
use super::{LayerTarget, Param, Project, Uid};
use crate::KeyRef;
use craft_plugin_review::recipe::{Field, Timing, TimingMode, TimingStep};
use effectcraft_keyframe::{Ease, Interp, Keyframe};
use effectcraft_project::{Comp, LayerId, LayerSource, Property};
use effectcraft_time::Tick;
use std::collections::{HashMap, HashSet};

mod curve;

pub(super) const TRACK_LIMIT: usize = 4096;
const TRACKS: [&str; 4] = ["position", "rotation", "opacity", "scale"];

pub(super) fn admit(comp: &Comp, ids: &[LayerId], keys: &[KeyRef], timing: Timing) -> Result<(), String> {
    if ids.is_empty() || ids.len() > Timing::LAYERS {
        return Err("Select one to 32 layers in order.".into());
    }
    timing.admit(if timing.mode.keys() { keys.len() } else { ids.len() })?;
    let mut unique = HashSet::new();
    for &id in ids {
        let l = comp.layer(id).ok_or("A selected layer is gone.")?;
        if !unique.insert(id) || l.switches.locked || !l.switches.video || matches!(l.source, LayerSource::Camera | LayerSource::Light { .. }) {
            return Err(format!("Select each visible, unlocked picture layer once. Check {}.", l.name));
        }
    }
    if timing.mode.keys() {
        let mut seen = HashSet::new();
        for &k in keys {
            if !unique.contains(&k.layer) || !seen.insert(k) {
                return Err("Select distinct keys belonging only to the approved layers.".into());
            }
        }
    }
    Ok(())
}

pub(super) struct Plan {
    pub first: Uid,
    pub report: Vec<String>,
    pub selection: Option<Vec<KeyRef>>,
    edits: Vec<Edit>,
}
enum Edit {
    Span(LayerId, Tick, Tick, Tick),
    Key(KeyRef, usize, Keyframe),
}
impl Plan {
    pub fn apply(&self, project: &mut Project, target: &LayerTarget) -> Result<(), String> {
        let comp = project.comp_mut(target.comp).ok_or("The composition is gone.")?;
        for edit in &self.edits {
            match edit {
                Edit::Span(id, start, a, b) => {
                    let l = comp.layer_mut(*id).ok_or("The timed layer is gone.")?;
                    (l.start_time, l.in_point, l.out_point) = (*start, *a, *b);
                }
                Edit::Key(k, i, next) => {
                    let key = comp
                        .layer_mut(k.layer)
                        .and_then(|l| l.transform_mut())
                        .and_then(|t| t.find_mut(k.prop))
                        .and_then(|p| p.keys.get_mut(*i))
                        .ok_or("A timed key disappeared.")?;
                    if key.time != k.time {
                        return Err("A selected key moved. Review the selection again.".into());
                    }
                    *key = next.clone();
                }
            }
        }
        Ok(())
    }
}

pub(super) fn plus(t: Tick, d: Tick) -> Result<Tick, String> {
    let v = t.0.checked_add(d.0).ok_or("Time overflow.")?;
    if !(Tick::MIN.0..=Tick::MAX.0).contains(&v) {
        return Err("The edit would leave the supported time range.".into());
    }
    Ok(Tick(v))
}
pub(super) fn short_name(name: &str) -> String {
    name.chars().take(64).collect()
}

pub(super) fn plan(
    target: &LayerTarget,
    timing: Timing,
    field: Option<&Field>,
    curve: Option<super::easing::Curve>,
    stopped: &dyn Fn() -> bool,
) -> Result<Plan, String> {
    let comp = target.project.comp(target.comp).ok_or("The composition is gone.")?;
    admit(comp, &target.layers, &target.keys, timing)?;
    let count = if timing.mode.keys() { target.keys.len() } else { target.layers.len() };
    let steps = timing.steps(field, count)?;
    let mut plan = if let Some(curve) = curve {
        if timing.mode != TimingMode::Ease {
            return Err("Only Ease can edit a curve.".into());
        }
        curve::plan(comp, &target.keys, curve, stopped)?
    } else if timing.mode.keys() {
        key_plan(comp, &target.keys, timing.mode, &steps, stopped)?
    } else {
        span_plan(comp, &target.layers, timing, &steps, stopped)?
    };
    if plan.edits.is_empty() {
        return Err("These settings leave every selected item unchanged. Adjust the selection or controls.".into());
    }
    plan.report.insert(0, format!("{} · {} changes", timing.mode.label(), plan.edits.len()));
    Ok(plan)
}

fn span_plan(comp: &Comp, ids: &[LayerId], timing: Timing, steps: &[TimingStep], stopped: &dyn Fn() -> bool) -> Result<Plan, String> {
    let rate = comp.frame_rate;
    let first = comp
        .layer(ids[0])
        .and_then(|l| l.transform())
        .and_then(|t| t.get("position").or_else(|| t.get("positionX")))
        .ok_or("No Position on the timing anchor.")?
        .uid;
    let mut edits = Vec::new();
    let mut report = Vec::new();
    let mut cursor = None;
    for rank in 0..ids.len() {
        if stopped() {
            return Err("Preview cancelled.".into());
        }
        let i = if timing.reverse { ids.len() - rank - 1 } else { rank };
        let id = ids[i];
        let layer = comp.layer(id).ok_or("A selected layer is gone.")?;
        let (start, a, b) = (layer.start_time, layer.in_point, layer.out_point);
        let TimingStep::Frames(frames) = steps[i] else { return Err("Expected a frame offset.".into()) };
        let d = rate.tick_of(i64::from(frames));
        let (s, x, y) = match timing.mode {
            TimingMode::Shift | TimingMode::Sequence => {
                let shift = if timing.mode == TimingMode::Sequence {
                    match cursor {
                        Some(t) => plus(t, d)? - a,
                        None => Tick(0),
                    }
                } else {
                    d
                };
                (plus(start, shift)?, plus(a, shift)?, plus(b, shift)?)
            }
            TimingMode::TrimIn => (start, plus(a, d)?, b),
            TimingMode::TrimOut => (start, a, plus(b, Tick(-d.0))?),
            _ => return Err("Expected a layer timing action.".into()),
        };
        if x >= y || y <= Tick(0) || x >= comp.duration || y - x < rate.tick_of(1) {
            return Err(format!("{} would be too short or outside the composition. Reduce the amount.", short_name(&layer.name)));
        }
        cursor = Some(y);
        report.push(format!("{} · {}…{} → {}…{} f", short_name(&layer.name), rate.frame_at(a), rate.frame_at(b), rate.frame_at(x), rate.frame_at(y)));
        if (start, a, b) != (s, x, y) {
            edits.push(Edit::Span(id, s, x, y));
        }
    }
    Ok(Plan { first, edits, report, selection: None })
}

pub(super) fn property(comp: &Comp, k: KeyRef) -> Result<(&'static str, &Property), String> {
    let transform = comp.layer(k.layer).and_then(|l| l.transform()).ok_or("Missing transform.")?;
    TRACKS
        .iter()
        .find_map(|&name| transform.get(name).filter(|p| p.uid == k.prop).map(|p| (name, p)))
        .ok_or("Select Position, Rotation, Scale or Opacity keys without separated dimensions.".into())
}

pub(super) fn describe(value: &Param) -> Result<String, String> {
    match value {
        Param::Scalar(x) if x.is_finite() => Ok(format!("{x:.3}")),
        Param::Vec3(p) if p.iter().all(|v| v.is_finite()) => Ok(format!("({:.2}, {:.2}, {:.2})", p[0], p[1], p[2])),
        _ => Err("Use numeric transform keys with finite values.".into()),
    }
}

fn key_plan(comp: &Comp, keys: &[KeyRef], mode: TimingMode, steps: &[TimingStep], stopped: &dyn Fn() -> bool) -> Result<Plan, String> {
    let mut checked = HashSet::new();
    let mut moves = HashMap::new();
    let mut selection = keys.to_vec();
    let mut source: Option<(&str, &Keyframe)> = None;
    let mut edits = Vec::new();
    let mut report = Vec::new();
    for (i, &k) in keys.iter().enumerate() {
        if stopped() {
            return Err("Preview cancelled.".into());
        }
        let (name, p) = property(comp, k)?;
        if checked.insert((k.layer, k.prop)) && (p.expr.is_some() || p.keys.len() > TRACK_LIMIT || p.keys.iter().any(|a| a.roving)) {
            return Err("Use tracks with up to 4096 keys and no expressions or roving keys.".into());
        }
        let index = p.keys.binary_search_by_key(&k.time, |a| a.time).map_err(|_| "A selected key no longer exists.")?;
        let old = &p.keys[index];
        if old.muted || old.in_ease.len() > 3 || old.out_ease.len() > 3 {
            return Err("Use active transform keys with up to three ease dimensions.".into());
        }
        let value = describe(&old.value)?;
        let l = comp.layer(k.layer).ok_or("A selected layer is gone.")?;
        let time = l.comp_time(k.time);
        let label = format!("{} · {} · {}f", short_name(&l.name), name, comp.frame_rate.frame_at(time));
        let mut next = old.clone();
        let change = match steps[i] {
            TimingStep::Frames(n) => {
                let at = plus(time, comp.frame_rate.tick_of(i64::from(n)))?;
                if at < l.in_point || at >= l.out_point || at < Tick(0) || at >= comp.duration {
                    return Err(format!("{label} would move outside its visible span."));
                }
                if n != 0 {
                    next.time = l.layer_time(at);
                }
                selection[i].time = next.time;
                moves.insert(k, next.time);
                format!("→ {}f", comp.frame_rate.frame_at(l.comp_time(next.time)))
            }
            TimingStep::Ease { incoming, outgoing } => {
                let n = if p.spatial { 1 } else { old.value.dims().max(1) };
                next.in_interp = Interp::Bezier;
                next.out_interp = Interp::Bezier;
                next.in_ease = vec![Ease { speed: 0.0, influence: f64::from(incoming) }; n];
                next.out_ease = vec![Ease { speed: 0.0, influence: f64::from(outgoing) }; n];
                next.continuous = false;
                next.auto_bezier = false;
                format!("→ {:.1}% in, {:.1}% out", 100. * incoming, 100. * outgoing)
            }
            TimingStep::Transfer => {
                if let Some((kind, key)) = source {
                    if name != kind || std::mem::discriminant(&old.value) != std::mem::discriminant(&key.value) {
                        return Err("Copy between the same transform property kind only.".into());
                    }
                    if mode == TimingMode::CopyValue {
                        next.value = key.value.clone();
                        format!("{value} → {}", describe(&key.value)?)
                    } else {
                        next.in_interp = key.in_interp;
                        next.out_interp = key.out_interp;
                        next.in_ease.clone_from(&key.in_ease);
                        next.out_ease.clone_from(&key.out_ease);
                        next.continuous = key.continuous;
                        next.auto_bezier = key.auto_bezier;
                        "← source easing".into()
                    }
                } else {
                    source = Some((name, old));
                    if mode == TimingMode::CopyValue { format!("source {value}") } else { "source easing".into() }
                }
            }
        };
        report.push(format!("{label} {change}"));
        if old != &next {
            edits.push(Edit::Key(k, index, next));
        }
    }
    // No implicit merging, crossing or moving unselected keys.
    if !moves.is_empty() {
        for &(layer, prop) in &checked {
            if stopped() {
                return Err("Preview cancelled.".into());
            }
            let (_, p) = property(comp, KeyRef { layer, prop, time: Tick(0) })?;
            let mut previous = None;
            for key in &p.keys {
                let time = key.time;
                let at = moves.get(&KeyRef { layer, prop, time }).copied().unwrap_or(time);
                if previous.is_some_and(|last| at <= last) {
                    return Err("The edit would merge or cross another key. Reduce the shift.".into());
                }
                previous = Some(at);
            }
        }
    }
    Ok(Plan { first: keys[0].prop, edits, report, selection: Some(selection) })
}
