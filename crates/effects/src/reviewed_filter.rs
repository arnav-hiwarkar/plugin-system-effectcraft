//! Native effect for the reviewed SDK filter. Only the typed recipe is persisted.
use crate::{Buf, EffectCtx, EffectSpec, Params, num, p, pct};
use craft_plugin_lab::filters::{Filter, Input};
use effectcraft_color::ColorSpace;
use effectcraft_keyframe::Value;
use effectcraft_project::{ColorEngine, ParamUi, ProjectSettings};
use effectcraft_raster::Px;

pub const ID: &str = "ec.color.reviewedfilter";

pub fn admit(settings: &ProjectSettings, adjustment: bool, size: [f64; 2]) -> Result<(), &'static str> {
    if adjustment {
        return Err("Filters require a source layer. Adjustment layers read the composite underneath.");
    }
    if settings.color_engine == ColorEngine::Ocio
        || !matches!(settings.working_space, None | Some(ColorSpace::Srgb | ColorSpace::Rec709))
        || (settings.working_space.is_none() && settings.working_gamma_24())
    {
        return Err("Choose built-in sRGB, Rec. 709 or unmanaged RGB with working gamma 2.2.");
    }
    if !size.iter().all(|v| v.is_finite() && *v > 0.) || size[0].ceil() * size[1].ceil() > 4096. * 2160. {
        return Err("Use a nonempty source of at most 8,847,360 pixels.");
    }
    Ok(())
}

pub(crate) fn spec() -> EffectSpec {
    EffectSpec {
        id: ID,
        name: "Reviewed Filter",
        category: "Color Correction",
        params: vec![p("mix", "Strength", num(100.), pct()), p("filter", "Reviewed filter", Value::Str(String::new()), ParamUi::Hidden)],
        render,
        gpu: false,
        float: true,
    }
}

fn parse(params: &Params) -> Result<(Filter, f32), &'static str> {
    let text = params.s("filter");
    if text.len() > 1024 {
        return Err("Saved filter is too large.");
    }
    let filter: Filter = serde_json::from_str(text).map_err(|_| "Cannot read the saved filter.")?;
    filter.validate()?;
    let Some(Value::Scalar(percent)) = params.get("mix") else {
        return Err("Missing filter Strength.");
    };
    if !percent.is_finite() {
        return Err("Filter Strength must be finite.");
    }
    Ok((filter, (percent.clamp(0., 100.) / 100.) as f32))
}

pub(crate) fn warning(params: &Params) -> Option<String> {
    parse(params).err().map(str::to_owned)
}

fn render(ctx: &EffectCtx, mut buf: Buf) -> Buf {
    let host = ctx.env.host;
    let draw = || {
        if ctx.adjustment {
            return Err("A filter cannot sample an adjustment layer.");
        }
        let space = ctx.env.working_space.unwrap_or(ColorSpace::Srgb);
        if !matches!(space, ColorSpace::Srgb | ColorSpace::Rec709) {
            return Err("Unsupported filter working primaries.");
        }
        let (filter, mix) = parse(ctx.params)?;
        let img = &buf.img;
        let size = [img.width as usize, img.height as usize];
        let curve = (!ctx.env.working_linear).then_some(space);
        process(filter, mix, size, &img.data, curve, || host.is_some_and(|h| h.render_stopped()))
    };
    match draw() {
        Ok(Some(data)) => buf.img.data = data,
        Ok(None) => {}
        Err(reason) => {
            if let Some(host) = host {
                host.effect_refused(reason);
            }
        }
    }
    buf
}

fn process(
    filter: Filter,
    mix: f32,
    [width, height]: [usize; 2],
    pixels: &[Px],
    curve: Option<ColorSpace>,
    stopped: impl Fn() -> bool,
) -> Result<Option<Vec<Px>>, &'static str> {
    let n = filter.cost(width, height)?.pixels;
    if n != pixels.len() {
        return Err("Filter source size changed.");
    }
    let check = || if stopped() { Err("Filter cancelled.") } else { Ok(()) };
    check()?;
    if mix == 0. {
        return Ok(None);
    }

    let mut source = Vec::new();
    let mut output = Vec::new();
    let mut mask = Vec::new();
    const MEMORY: &str = "Insufficient filter frame memory.";
    source.try_reserve_exact(n).map_err(|_| MEMORY)?;
    output.try_reserve_exact(n).map_err(|_| MEMORY)?;
    mask.try_reserve_exact(n).map_err(|_| MEMORY)?;
    for chunk in pixels.chunks(1024) {
        check()?;
        for &[r, g, b, a] in chunk {
            if !(0.0..=1.).contains(&a) || ![r, g, b].iter().all(|v| v.is_finite()) {
                return Err("Invalid filter source sample.");
            }
            let decode = |v: f32| if a == 0. { 0. } else { curve.map_or(v / a, |c| c.decode(v / a)) };
            source.push([decode(r), decode(g), decode(b), a]);
        }
        output.resize(source.len(), [0.; 4]);
        mask.resize(source.len(), 255);
    }
    filter.render(Input { width, height, source: &source, mask: &mask }, &mut output, &stopped)?;
    // The kit moves straight pixels including alpha. Interpolate associated
    // linear values so keyed-out green cannot tint a fractional matte.
    for (i, (dst, src)) in output.iter_mut().zip(source).enumerate() {
        if i % 1024 == 0 {
            check()?;
        }
        if *dst == src {
            *dst = pixels[i];
            continue;
        }
        let alpha = src[3] * (1. - mix) + dst[3] * mix;
        for c in 0..3 {
            let v = src[c] * src[3] * (1. - mix) + dst[c] * dst[3] * mix;
            dst[c] = if alpha == 0. { 0. } else { curve.map_or(v, |space| space.encode(v / alpha) * alpha) };
        }
        dst[3] = alpha;
    }
    check()?;
    Ok(Some(output))
}

#[cfg(test)]
mod tests;
