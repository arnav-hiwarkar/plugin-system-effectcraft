//! Preview the proposed effect on one real layer, in the same CPU stack used on reopen.
use super::{Frame, ItemKind, LayerSource, LayerTarget, Session, Tick, Value, wipe};
use craft_plugin_review::field::filters::Filter;
use effectcraft_color::ColorSpace;
use effectcraft_effects::reviewed_filter::{ID, admit};
use effectcraft_project::{FootageKind, build::Ids};
use effectcraft_render::{Backend, CancellableFootage, RenderOpts, Renderer};
use std::sync::{Arc, OnceLock, atomic::AtomicBool};

pub(super) fn label(filter: Filter) -> &'static str {
    match filter {
        Filter::ChromaKey { .. } => "Add Chroma Key",
        Filter::PixelSort { .. } => "Add Pixel Sort",
    }
}

fn source(t: &LayerTarget, filter: Filter) -> Result<[f64; 2], String> {
    const SELECT: &str = "Select one unlocked, visible 2D solid or footage layer with effects enabled at the playhead.";
    let comp = t.project.comp(t.comp).ok_or(SELECT)?;
    let layer = comp.layer(t.layer).ok_or(SELECT)?;
    let sw = &layer.switches;
    if t.layers.len() != 1
        || sw.locked
        || !sw.video
        || !sw.effects
        || sw.three_d
        || sw.collapse
        || sw.guide
        || layer.environment
        || layer.environment_background
        || !layer.is_active_at(t.time)
        || t.time < Tick::ZERO
        || t.time >= comp.duration
        || (comp.any_solo() && !sw.solo)
        || layer.effects().is_none_or(|fx| !fx.enabled)
    {
        return Err(SELECT.into());
    }
    let item = t.project.item(layer.source.item().ok_or(SELECT)?).ok_or(SELECT)?;
    let (w, h, aspect) = match (&layer.source, &item.kind) {
        (LayerSource::Solid { .. }, ItemKind::Solid(s)) => (s.width, s.height, s.pixel_aspect),
        (LayerSource::Footage { .. }, ItemKind::Footage(f))
            if f.has_video && !f.missing && matches!(f.kind, FootageKind::Still | FootageKind::Video | FootageKind::Sequence) =>
        {
            (f.width, f.height, f.pixel_aspect)
        }
        _ => return Err(SELECT.into()),
    };
    if aspect != 1. || comp.pixel_aspect != 1. || item.proxy.is_some() || t.project.item(t.comp).is_none_or(|i| i.proxy.is_some()) {
        return Err("Choose a square-pixel composition and source without proxies.".into());
    }
    let size = [f64::from(w), f64::from(h)];
    admit(&t.project.settings, sw.adjustment, size)?;
    filter.cost(w as usize, h as usize)?;
    Ok(size)
}

pub(super) fn describe(t: &LayerTarget, filter: Filter) -> Result<String, String> {
    let [w, h] = source(t, filter)?;
    let layer = t.project.comp(t.comp).and_then(|c| c.layer(t.layer)).ok_or("Missing layer.")?;
    let settings = match filter {
        Filter::ChromaKey { screen, tolerance, softness, refine, despill } => {
            format!("Linear RGB {screen:?} · tolerance {tolerance} · softness {softness} · refine {refine} · despill {despill}")
        }
        Filter::PixelSort { direction, luminance: [low, high], max_run } => {
            format!("{direction:?} · linear luminance {low} to {high} · up to {max_run} pixels per run")
        }
    };
    Ok(format!(
        "{} · {} (#{}) · {} × {} · {:.4} s\nRead this layer after masks and existing effects. Append one CPU filter at 100% Strength for the layer duration. Preview the layer alone.\n{settings}",
        label(filter),
        layer.name,
        t.layer.0,
        w,
        h,
        t.time.seconds()
    ))
}

pub(super) fn job(
    session: &Session,
    t: LayerTarget,
    filter: Filter,
) -> impl FnOnce(Arc<AtomicBool>, &dyn Fn() -> bool) -> Result<wipe::Staged, String> + Send + 'static + use<> {
    let footage = session.footage.clone();
    let expr = session.expr.clone();
    let opts = session.render_opts(RenderOpts { scale: 1., backend: Backend::Cpu, ..Default::default() });
    move |cancel, stopped| {
        let check = || if stopped() { Err("Filter preview cancelled.") } else { Ok(()) };
        check()?;
        let size = source(&t, filter)?;
        let mut project = (*t.project).clone();
        let spec = effectcraft_effects::find(ID).ok_or("Filter unavailable.")?;
        let name = match filter {
            Filter::ChromaKey { .. } => "Chroma Key",
            Filter::PixelSort { .. } => "Pixel Sort",
        };
        let mut group = effectcraft_effects::instantiate(spec, &mut Ids(&mut project.next_id), name, size);
        group.get_mut("filter").ok_or("Missing filter settings.")?.value = Value::Str(serde_json::to_string(&filter).map_err(|e| e.to_string())?);
        let fx = project.comp_mut(t.comp).and_then(|c| c.layer_mut(t.layer)).and_then(|l| l.props.sub_mut("effects")).ok_or("Missing effects.")?;
        fx.children.push(group.into());
        let count = fx.groups().count();
        check()?;
        let input = CancellableFootage { inner: footage.as_ref(), cancel };
        let refusal = OnceLock::new();
        let mut renderer = Renderer::new(&project, &input, opts);
        renderer.expr = expr.as_deref();
        renderer.effect_refusal = Some(&refusal);
        let ctx = renderer.eval_ctx(t.comp, t.time).ok_or("Missing composition.")?;
        let layer = ctx.comp.layer(t.layer).ok_or("Missing layer.")?;
        let buf = renderer.layer_input(&ctx, layer, count).ok_or("Could not read the selected layer frame.")?;
        check()?;
        if let Some(reason) = refusal.get() {
            return Err((*reason).into());
        }
        let img = &buf.img;
        let (w, h) = (img.width as usize, img.height as usize);
        if buf.scale != 1. || filter.cost(w, h)?.pixels != img.data.len() {
            return Err("Full-resolution layer unavailable.".into());
        }
        let scale = (288. / w as f64).min(162. / h as f64).min(1.);
        let size = [w, h].map(|n| (n as f64 * scale).round().max(1.) as usize);
        let pipe = renderer.pipe();
        let curve = pipe.space.unwrap_or(ColorSpace::Srgb);
        let mut rgba = Vec::with_capacity(size[0] * size[1] * 4);
        let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
        for y in 0..size[1] {
            check()?;
            for x in 0..size[0] {
                let sample = |i: usize, n: usize, m: usize| ((i as f64 + 0.5) * n as f64 / m as f64).floor() as usize;
                let [r, g, b, a] = img.data[sample(y, h, size[1]) * w + sample(x, w, size[0])];
                rgba.extend([r, g, b].map(|v| {
                    if a <= 0. {
                        return 0;
                    }
                    let linear = if pipe.linear { v / a } else { curve.decode(v / a) };
                    byte(ColorSpace::Srgb.encode(linear))
                }));
                rgba.push(byte(a));
            }
        }
        check()?;
        let frame =
            Frame {
                seconds: t.time.seconds(), particles: vec![], lines: vec![], detail: format!("{name} · {w} × {h} · layer before styles and compositing")
            };
        Ok(wipe::Staged {
            project,
            frames: vec![frame],
            images: vec![wipe::Image { size, rgba }],
            summary: "Full-resolution CPU filter · sRGB thumbnail with alpha · edit Strength in Effect Controls after applying".into(),
        })
    }
}

#[cfg(test)]
mod tests;
