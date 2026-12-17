use super::{Frame, ItemKind, Keyframe, Layer, LayerSource, LayerTarget, Session, Tick, Value, filter, wipe};
use craft_plugin_review::field::reveal::Reveal;
use effectcraft_effects::reveal::{ID, admit};
use effectcraft_project::{FieldOrder, FootageKind, build::Ids};
use effectcraft_render::{
    Backend, CancellableFootage, RenderOpts, Renderer,
    reads::{FileStamp, ReadFiles, ReadLog},
};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

const INPUT: &str = "Choose one unlocked 2D solid or PNG still with static masks, no effects, expressions, links, blur or frame blending.";
const RANGE: &str = "Start on a frame with at least three frames left in the layer and work area.";
const CHANGED: &str = "Reveal source changed. Reload and review again.";

struct Source<'a> {
    layer: &'a Layer,
    path: Option<&'a str>,
    size: [u32; 2],
    samples: [Tick; 3],
}

fn source(t: &LayerTarget) -> Result<Source<'_>, String> {
    let size = filter::layer_size(t)?;
    admit(size[0], size[1])?;
    let comp = t.project.comp(t.comp).ok_or(INPUT)?;
    let layer = comp.layer(t.layer).ok_or(INPUT)?;
    let mut dynamic = false;
    layer.props.walk("", &mut |_, p| dynamic |= p.expr.is_some());
    let masks = layer.masks().ok_or(INPUT)?;
    masks.walk("", &mut |_, p| dynamic |= !p.keys.is_empty());
    if dynamic
        || !layer.props.enabled
        || !masks.enabled
        || masks.children.len() > 64
        || layer.effects().is_none_or(|fx| !fx.children.is_empty())
        || layer.stretch != 100.
        || layer.flow.is_some()
        || !layer.referenced_layers().is_empty()
        || layer.switches.motion_blur
        || layer.switches.frame_blend != Default::default()
    {
        return Err(INPUT.into());
    }
    let path = match layer.source {
        LayerSource::Solid { .. } => None,
        LayerSource::Footage { item } => {
            let Some(ItemKind::Footage(f)) = t.project.item(item).map(|i| &i.kind) else { return Err(INPUT.into()) };
            let path = Path::new(&f.path);
            if f.kind != FootageKind::Still
                || !path.is_absolute()
                || !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                || f.path.chars().any(char::is_control)
                || f.layer.is_some()
                || !f.sequence.is_empty()
                || f.fields != FieldOrder::Off
                || f.data.is_some()
                || f.has_audio
            {
                return Err(INPUT.into());
            }
            Some(f.path.as_str())
        }
        _ => return Err(INPUT.into()),
    };
    let rate = comp.frame_rate;
    let until = comp.work_area.1.min(comp.duration).min(layer.out_point);
    if rate.num <= 0 || rate.den <= 0 || t.time < comp.work_area.0 || until <= t.time || rate.snap(t.time) != t.time {
        return Err(RANGE.into());
    }
    let first = rate.frame_at(t.time);
    let last = rate.frame_at(Tick(until.0 - 1));
    if last.saturating_sub(first) < 2 {
        return Err(RANGE.into());
    }
    let samples = [t.time, rate.tick_of(first + (last - first) / 2), rate.tick_of(last)];
    if samples[0] >= samples[1] || samples[1] >= samples[2] || samples[2] >= until || samples.iter().any(|at| at.0.checked_sub(layer.start_time.0).is_none()) {
        return Err(RANGE.into());
    }
    Ok(Source { layer, path, size, samples })
}

pub(super) fn describe(t: &LayerTarget, settings: &Reveal) -> Result<String, String> {
    settings.validate()?;
    let Source { layer, path, size: [w, h], samples } = source(t)?;
    Ok(format!(
        "{} (#{}) · {w} × {h} · {}\nRead only this source and its static masks before transforms. Preview three CPU samples. Add Progress keys from {:.4} to {:.4} s.\nSeeds (x, y from top left) {:?} · threshold {} · feather {} · reveal interval {}–{}",
        layer.name,
        layer.id.0,
        path.unwrap_or("Project solid"),
        samples[0].seconds(),
        samples[2].seconds(),
        settings.seeds,
        settings.threshold,
        settings.feather,
        settings.start,
        settings.end
    ))
}

pub(super) fn approve(t: &LayerTarget) -> Result<Option<FileStamp>, String> {
    let Some(path) = source(t)?.path else { return Ok(None) };
    match FileStamp::native(path) {
        Some(stamp @ FileStamp::Native { len: 1..=67_108_864, modified: Some(_) }) => Ok(Some(stamp)),
        _ => Err("Choose an available PNG of at most 64 MiB with a modification time.".into()),
    }
}

pub(super) fn job(
    session: &Session,
    t: LayerTarget,
    settings: Reveal,
    approved: Option<FileStamp>,
) -> impl FnOnce(Arc<AtomicBool>, &dyn Fn() -> bool) -> Result<(wipe::Staged, ReadFiles), String> + Send + 'static + use<> {
    let footage = session.review_footage();
    let opts = session.render_opts(RenderOpts { scale: 1., backend: Backend::Cpu, ..Default::default() });
    move |cancel, stopped| {
        let check = || if stopped() { Err("Reveal cancelled.") } else { Ok(()) };
        check()?;
        settings.validate()?;
        let Source { layer, path, size, samples } = source(&t)?;
        if approve(&t)? != approved {
            return Err(CHANGED.into());
        }
        if let Some(file) = path
            && image::image_dimensions(file).map_err(|_| CHANGED)? != (size[0], size[1])
        {
            return Err(CHANGED.into());
        }
        check()?;
        let mut project = (*t.project).clone();
        let spec = effectcraft_effects::find(ID).ok_or("Reveal unavailable.")?;
        let mut group = effectcraft_effects::instantiate(spec, &mut Ids(&mut project.next_id), spec.name, size.map(f64::from));
        group.get_mut("reveal").ok_or(INPUT)?.value = Value::Str(serde_json::to_string(&settings).map_err(|e| e.to_string())?);
        group.get_mut("progress").ok_or(INPUT)?.keys =
            vec![Keyframe::new(layer.layer_time(samples[0]), Value::Scalar(0.)), Keyframe::new(layer.layer_time(samples[2]), Value::Scalar(100.))];
        project.comp_mut(t.comp).and_then(|c| c.layer_mut(t.layer)).and_then(|l| l.props.sub_mut("effects")).ok_or(INPUT)?.children.push(group.into());
        let input = CancellableFootage { inner: footage.as_ref(), cancel };
        let log = ReadLog::new();
        let mut renderer = Renderer::new(&project, &input, opts);
        renderer.reads = Some(&log);
        let mut frames = Vec::new();
        let mut images = Vec::new();
        for at in samples {
            check()?;
            let ctx = renderer.eval_ctx(t.comp, at).ok_or(INPUT)?;
            let layer = ctx.comp.layer(t.layer).ok_or(INPUT)?;
            let buf = renderer.layer_input_checked(&ctx, layer, 1)?;
            if buf.scale != 1. || [buf.img.width, buf.img.height] != size || buf.img.data.len() != size[0] as usize * size[1] as usize {
                return Err(CHANGED.into());
            }
            images.push(filter::thumbnail(&renderer, &buf, stopped)?);
            let percent = 100. * (at - samples[0]).seconds() / (samples[2] - samples[0]).seconds();
            frames.push(Frame {
                seconds: at.seconds(),
                particles: vec![],
                lines: vec![],
                detail: format!("Connected Reveal · {percent:.1}% Progress · {:.4} s", at.seconds()),
            });
        }
        let files = log.files();
        if files.len() != usize::from(path.is_some()) || path.and_then(|p| files.get(p)) != approved {
            return Err(CHANGED.into());
        }
        filter::verify(&files, stopped)?;
        check()?;
        let summary = "Selected layer after masks · sRGB thumbnails with alpha · edit both Progress keys in Effect Controls".into();
        Ok((wipe::Staged { project, frames, images, summary }, files))
    }
}

#[cfg(test)]
mod tests;
