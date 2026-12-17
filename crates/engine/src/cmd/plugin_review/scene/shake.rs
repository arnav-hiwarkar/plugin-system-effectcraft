use super::*;
use craft_plugin_review::field::shake::{Key, Shake};

fn elapsed(ms: u32) -> Tick {
    Tick::from_units(i64::from(ms), 1000)
}

pub(super) fn describe(t: &LayerTarget, shake: &Shake) -> Result<String, String> {
    let c = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let cover = shake.sample([c.width, c.height], 0)?.scale_percent;
    let [id] = t.layers.as_ref() else { return Err("Select one composition-sized 2D precomp.".into()) };
    let layer = c.layer(*id).ok_or("Missing selection.")?;
    let LayerSource::Comp { item } = layer.source else { return Err("Select a composition-sized precomp.".into()) };
    let source = t.project.comp(item).ok_or("Missing source composition.")?;
    let end = t.time + elapsed(shake.attack_ms + shake.sustain_ms + shake.release_ms);
    let sw = &layer.switches;
    if item == t.comp
        || source.pixel_aspect != 1.
        || c.pixel_aspect != 1.
        || (source.width, source.height) != (c.width, c.height)
        || sw.three_d
        || sw.collapse
        || sw.locked
        || sw.guide
        || sw.adjustment
        || !sw.video
        || layer.parent.is_some()
        || !matches!(layer.auto_orient, AutoOrient::Off)
        || layer.track_matte.is_some()
        || layer.preserve_transparency
        || layer.masks().is_some_and(|g| !g.children.is_empty())
    {
        return Err("Use an unlocked, visible, independent 2D precomp matching the square-pixel canvas, without collapse, masks, matte or auto-orient.".into());
    }
    if t.time < Tick::ZERO
        || end >= c.duration
        || !layer.is_active_at(t.time)
        || !layer.is_active_at(end)
        || !layer.stretch.is_finite()
        || layer.stretch <= 0.
        || layer.layer_time(t.time) < Tick::ZERO
        || layer.layer_time(end) >= source.duration
        || layer.props.prop("timeRemap").is_some()
    {
        return Err("Reserve the full shake through its final key on the composition, layer and source. Use forward playback without time remapping.".into());
    }
    let tr = layer.transform().ok_or("Missing transform.")?;
    let center = Value::Vec3([f64::from(c.width) / 2., f64::from(c.height) / 2., 0.]);
    for (name, value) in
        [("anchor", center.clone()), ("position", center), ("scale", Value::Vec3([100.; 3])), ("rotation", Value::Scalar(0.)), ("opacity", Value::Scalar(100.))]
    {
        let p = tr.get(name).ok_or("Missing precomp transform.")?;
        if p.value != value || p.hold_only || p.static_only {
            return Err("Center the anchor and position and reset scale, rotation and opacity.".into());
        }
    }
    if tr.props().any(|p| p.expr.is_some() || !p.keys.is_empty()) {
        return Err("Choose a precomp without transform keys or expressions.".into());
    }
    let blur = if shake.shutter_angle == 0. {
        "Optional change disables motion blur on this layer only.".to_owned()
    } else {
        format!(
            "Optional change enables layer and composition blur, affecting other blurred layers. Shutter {}°, phase {}°, {} samples.",
            shake.shutter_angle,
            -shake.shutter_angle / 2.,
            shake.motion_blur_samples
        )
    };
    Ok(format!(
        "Composition #{} · precomp layer #{} · {:.4}–{:.4} s · Position, Rotation and Scale · seed {}, {} Hz\nUse opaque content. Cover scale {:.2}% persists outside the move. Transparency can reveal edges.\n{blur} Render queue overrides stay unchanged.",
        t.comp.0,
        id.0,
        t.time.seconds(),
        end.seconds(),
        shake.seed,
        shake.frequency_hz,
        cover
    ))
}

fn frame(key: Key, at: Tick, [w, h]: [f64; 2]) -> Frame {
    let [dx, dy] = key.offset_px;
    let (s, c) = key.rotation_deg.to_radians().sin_cos();
    let scale = key.scale_percent / 100.;
    let transform = |[x, y]: [f64; 2]| [dx + scale * (x * c - y * s), dy + scale * (x * s + y * c)];
    let canvas = [[-w, -h], [w, -h], [w, h], [-w, h], [-w, -h]];
    Frame {
        seconds: at.seconds(),
        particles: vec![],
        lines: vec![
            canvas.to_vec(),
            canvas.map(transform).to_vec(),
            vec![transform([-w, 0.]), transform([w, 0.])],
            vec![transform([0., -h]), transform([0., h])],
        ],
        detail: format!("Offset {dx:.2}, {dy:.2} px · {:.3}° · {:.2}%", key.rotation_deg, key.scale_percent),
    }
}

pub(super) fn stage(t: &LayerTarget, shake: &Shake, change_blur: bool, stopped: &dyn Fn() -> bool) -> Result<(Project, Vec<Frame>, String), String> {
    describe(t, shake)?;
    let mut project = (*t.project).clone();
    let c = project.comp_mut(t.comp).ok_or("Missing composition.")?;
    let size = [c.width, c.height];
    let center = size.map(|v| f64::from(v) / 2.);
    let step = (250. / shake.frequency_hz).floor().min(16.) as u32;
    let plan = shake.bake(size, step, stopped)?;
    let blur = plan.blur;
    let layer = c.layer_mut(t.layer).ok_or("Missing precomp.")?;
    let mut frames = Vec::with_capacity(plan.keys.len());
    for key in plan.keys {
        if stopped() {
            return Err("Cancelled.".into());
        }
        let at = t.time + elapsed(key.time_ms);
        let time = layer.layer_time(at);
        let [dx, dy] = key.offset_px;
        for (path, value) in [
            ("transform/position", Value::Vec3([center[0] + dx, center[1] + dy, 0.])),
            ("transform/rotation", Value::Scalar(key.rotation_deg)),
            ("transform/scale", Value::Vec3([key.scale_percent, key.scale_percent, 100.])),
        ] {
            let p = layer.props.prop_mut(path).ok_or("Missing shake channel.")?;
            if p.keys.last().is_some_and(|k| k.time >= time) {
                return Err("Shake keys collide in layer time.".into());
            }
            let mut k = Keyframe::new(time, value);
            k.spatial_auto = false;
            p.keys.push(k);
        }
        frames.push(frame(key, at, center));
    }
    let changes = if !change_blur {
        "Blur unchanged".to_owned()
    } else if blur.shutter_angle == 0. {
        layer.switches.motion_blur = false;
        "Layer blur off".to_owned()
    } else {
        layer.switches.motion_blur = true;
        c.enable_motion_blur = true;
        c.shutter_angle = blur.shutter_angle;
        c.shutter_phase = blur.shutter_phase;
        c.motion_blur_samples = blur.motion_blur_samples;
        format!("Layer and composition blur on · {}° / {}° · {} samples", blur.shutter_angle, blur.shutter_phase, blur.motion_blur_samples)
    };
    let summary = format!("{} linear keys per channel · {changes}\nFixed canvas and moving precomp with crosshairs. Geometry only, before blur.", frames.len());
    Ok((project, frames, summary))
}

#[cfg(test)]
mod tests;
