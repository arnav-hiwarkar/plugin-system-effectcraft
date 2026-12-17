//! Convert the approved selection into segments in native layer time.
use std::borrow::Cow;
use std::collections::HashMap;

use craft_plugin_review::easing::{Change, Curve, Segment, SelectedKey, Velocity};
use effectcraft_keyframe::{Ease, Interp, Keyframe, spatial_segment_length};
use effectcraft_project::{Comp, Property};

use super::{Edit, KeyRef, Param, Plan, TRACK_LIMIT, property, short_name};

fn active_track(p: &Property) -> Result<Cow<'_, [Keyframe]>, String> {
    if p.expr.is_some() || p.hold_only || p.static_only || p.keys.len() > TRACK_LIMIT || p.keys.iter().any(|k| k.roving) {
        return Err("Use editable tracks with up to 4096 keys and no expressions or roving keys.".into());
    }
    if p.keys.windows(2).any(|pair| pair[0].time >= pair[1].time) {
        return Err("Use distinct key times in increasing order.".into());
    }
    Ok(if p.keys.iter().any(|k| k.muted) { Cow::Owned(p.keys.iter().filter(|k| !k.muted).cloned().collect()) } else { Cow::Borrowed(&p.keys) })
}

fn segment(keys: &[Keyframe], i: usize, name: &str, spatial: bool) -> Result<Segment, String> {
    let (a, b) = (&keys[i], &keys[i + 1]);
    let seconds = b.time.seconds() - a.time.seconds();
    let change = match (name, spatial, &a.value, &b.value) {
        ("rotation" | "opacity", false, Param::Scalar(x), Param::Scalar(y)) => Change::Scalar(y - x),
        ("scale", false, Param::Vec3(x), Param::Vec3(y)) => Change::Components(std::array::from_fn(|d| y[d] - x[d])),
        ("position", true, Param::Vec3(_), Param::Vec3(_)) => Change::Path(spatial_segment_length(keys, i)),
        _ => return Err("Use matching native transform values on adjacent keys.".into()),
    };
    Ok(Segment { seconds, change })
}

fn native(values: Vec<Velocity>) -> Vec<Ease> {
    values.into_iter().map(|v| Ease { speed: v.speed, influence: v.influence }).collect()
}

fn summary(values: &[Ease]) -> String {
    let speeds = values.iter().map(|v| format!("{:.4}", v.speed)).collect::<Vec<_>>().join(", ");
    format!("{speeds} /s at {:.2}%", values[0].influence * 100.)
}

pub(super) fn plan(comp: &Comp, keys: &[KeyRef], curve: Curve, stopped: &dyn Fn() -> bool) -> Result<Plan, String> {
    let mut tracks = HashMap::new();
    let mut selected = Vec::with_capacity(keys.len());
    let mut sources = Vec::with_capacity(keys.len());
    for &id in keys {
        if stopped() {
            return Err("Preview cancelled.".into());
        }
        let (name, p) = property(comp, id)?;
        let layer = comp.layer(id.layer).ok_or("Missing layer.")?;
        let active = match tracks.entry((id.layer, id.prop)) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let mut count = 0usize;
                layer.props.walk("", &mut |_, prop| count += usize::from(prop.uid == id.prop));
                if count != 1 || comp.layers.iter().filter(|l| l.id == id.layer).count() != 1 {
                    return Err("Ambiguous layer or property identity.".into());
                }
                entry.insert(active_track(p)?)
            }
        };
        let active: &[Keyframe] = active.as_ref();
        let index = p.keys.binary_search_by_key(&id.time, |k| k.time).map_err(|_| "A selected key is missing.")?;
        let old = &p.keys[index];
        if old.muted || old.in_ease.len() > 3 || old.out_ease.len() > 3 {
            return Err("Select active transform keys with up to three ease dimensions.".into());
        }
        let i = active.binary_search_by_key(&id.time, |k| k.time).map_err(|_| "Missing active key.")?;
        let at = |j| segment(active, j, name, p.spatial);
        selected.push(SelectedKey {
            id,
            locked: layer.switches.locked,
            incoming: i.checked_sub(1).map(at).transpose()?,
            outgoing: (i + 1 < active.len()).then(|| at(i)).transpose()?,
        });
        let frame = comp.frame_rate.frame_at(layer.comp_time(id.time));
        sources.push((index, old, format!("{} · {name} · {frame}f", short_name(&layer.name))));
    }
    let mut edits = Vec::new();
    let mut report = Vec::new();
    for (proposal, (index, old, mut label)) in curve.propose(&selected)?.into_iter().zip(sources) {
        let mut next = old.clone();
        if let Some(values) = proposal.incoming {
            next.in_interp = Interp::Bezier;
            next.in_ease = native(values);
            label.push_str(&format!(" · in {}", summary(&next.in_ease)));
        }
        if let Some(values) = proposal.outgoing {
            next.out_interp = Interp::Bezier;
            next.out_ease = native(values);
            label.push_str(&format!(" · out {}", summary(&next.out_ease)));
        }
        next.auto_bezier = false;
        next.continuous = false;
        if old != &next {
            edits.push(Edit::Key(proposal.id, index, next));
        }
        report.push(label);
    }
    Ok(Plan { first: keys[0].prop, edits, report, selection: Some(keys.to_vec()) })
}
