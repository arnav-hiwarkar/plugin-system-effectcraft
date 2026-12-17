use super::{Frame, LayerTarget, Value, filter, wipe};
use craft_plugin_review::field::pattern::Motion;
use effectcraft_effects::tile_motion::ID;
use effectcraft_project::build::Ids;

fn source(t: &LayerTarget) -> Result<[u32; 2], String> {
    let size = filter::layer_size(t)?;
    let comp = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let layer = comp.layer(t.layer).ok_or("Missing solid.")?;
    if comp.layers.iter().filter(|l| l.id == t.layer).count() != 1
        || layer.in_point != layer.start_time
        || comp.frame_rate.num <= 0
        || comp.frame_rate.den <= 0
        || wipe::plain_solid(t, comp, layer, 100.).is_err()
    {
        return Err("Select one untrimmed composition-sized solid with default transforms and switches. Remove effects, masks, styles and links first.".into());
    }
    Ok(size)
}

pub(super) fn describe(t: &LayerTarget, motion: &Motion) -> Result<String, String> {
    motion.validate()?;
    let [w, h] = source(t)?;
    let layer = t.project.comp(t.comp).and_then(|c| c.layer(t.layer)).ok_or("Missing solid.")?;
    Ok(format!(
        "{} (#{}) · {w} × {h} · {} × {} px tile · {} frames · travel {:?} tiles per loop\nReplace this layer’s pixels and alpha with one looping texture from the layer start. The original solid stays intact.",
        layer.name, layer.id.0, motion.period[0], motion.period[1], motion.frames, motion.travel
    ))
}

pub(super) fn stage(t: &LayerTarget, motion: &Motion, stopped: &dyn Fn() -> bool) -> Result<wipe::Staged, String> {
    let canvas = source(t)?;
    let comp = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let tile = motion.prepare(stopped)?;
    let scale = (288. / f64::from(canvas[0])).min(162. / f64::from(canvas[1])).min(1.);
    let size = canvas.map(|n| (f64::from(n) * scale).round().max(1.) as u32);
    let mut frames = Vec::new();
    let mut images = Vec::new();
    let duration = u64::from(motion.frames);
    let intervals = duration.min(13);
    for i in 0..=intervals {
        let frame = i * duration / intervals;
        let mut rgba = vec![0; (size[0] * size[1] * 4) as usize];
        tile.render_rgba8(frame, canvas, size, &mut rgba, stopped)?;
        images.push(wipe::Image { size: size.map(|n| n as usize), rgba });
        frames.push(Frame {
            seconds: frame as f64 / comp.frame_rate.as_f64(),
            particles: vec![],
            lines: vec![],
            detail: format!("Texture · loop frame {frame} of {duration}"),
        });
    }
    if stopped() {
        return Err("Texture cancelled.".into());
    }
    let mut project = (*t.project).clone();
    let spec = effectcraft_effects::find(ID).ok_or("Texture effect unavailable.")?;
    let mut group = effectcraft_effects::instantiate(spec, &mut Ids(&mut project.next_id), spec.name, canvas.map(f64::from));
    group.get_mut("motion").ok_or("Missing texture settings.")?.value = Value::Str(serde_json::to_string(motion).map_err(|e| e.to_string())?);
    let fx = project.comp_mut(t.comp).and_then(|c| c.layer_mut(t.layer)).and_then(|l| l.props.sub_mut("effects")).ok_or("Missing effects.")?;
    fx.children.push(group.into());
    Ok(wipe::Staged {
        project,
        frames,
        images,
        summary: "One full loop in isolation, including the return to frame zero. Layer duration stays unchanged. Edit Phase in Effect Controls.".into(),
    })
}

#[cfg(test)]
mod tests;
