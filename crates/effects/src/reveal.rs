use crate::{Buf, EffectCtx, EffectSpec, Params, num, p, pct};
use craft_plugin_lab::reveal::Reveal;
use effectcraft_keyframe::Value;
use effectcraft_project::ParamUi;
use effectcraft_raster::Px;

pub const ID: &str = "ec.transition.connectedreveal";

pub fn admit(width: u32, height: u32) -> Result<(), &'static str> {
    if width == 0 || height == 0 || width.max(height) > 4096 || u64::from(width) * u64::from(height) > 4_194_304 {
        return Err("Use a reveal source up to 4096 pixels per side and 4,194,304 pixels total.");
    }
    Ok(())
}

pub(crate) fn spec() -> EffectSpec {
    EffectSpec {
        id: ID,
        name: "Connected Reveal",
        category: "Transition",
        params: vec![p("progress", "Progress", num(0.), pct()), p("reveal", "Reveal settings", Value::Str(String::new()), ParamUi::Hidden)],
        render,
        gpu: false,
        float: true,
    }
}

fn parse(params: &Params) -> Result<(Reveal, f32), &'static str> {
    let text = params.s("reveal");
    if text.len() > 8192 {
        return Err("Saved reveal is too large.");
    }
    let settings: Reveal = serde_json::from_str(text).map_err(|_| "Cannot read saved reveal settings.")?;
    settings.validate()?;
    let Some(Value::Scalar(percent)) = params.get("progress") else {
        return Err("Missing reveal Progress.");
    };
    if !percent.is_finite() {
        return Err("Reveal Progress must be finite.");
    }
    Ok((settings, (percent.clamp(0., 100.) / 100.) as f32))
}

pub(crate) fn warning(params: &Params) -> Option<String> {
    parse(params).err().map(str::to_owned)
}

fn render(ctx: &EffectCtx, mut buf: Buf) -> Buf {
    let host = ctx.env.host;
    let draw = || {
        if ctx.adjustment {
            return Err("Connected Reveal requires a source layer.");
        }
        let (settings, progress) = parse(ctx.params)?;
        let img = &buf.img;
        process(&settings, img.width, img.height, &img.data, progress, || host.is_some_and(|h| h.render_stopped()))
    };
    match draw() {
        Ok(output) => buf.img.data = output,
        Err(reason) => {
            if let Some(host) = host {
                host.effect_refused(reason);
            }
        }
    }
    buf
}

fn process(settings: &Reveal, width: u32, height: u32, pixels: &[Px], progress: f32, stopped: impl Fn() -> bool) -> Result<Vec<Px>, &'static str> {
    admit(width, height)?;
    if pixels.len() != width as usize * height as usize {
        return Err("Reveal source dimensions changed.");
    }
    let check = || if stopped() { Err("Reveal cancelled.") } else { Ok(()) };
    check()?;
    let mut alpha = Vec::new();
    let mut output = Vec::new();
    const MEMORY: &str = "Insufficient memory for reveal.";
    alpha.try_reserve_exact(pixels.len()).map_err(|_| MEMORY)?;
    for block in pixels.chunks(1024) {
        check()?;
        alpha.extend(block.iter().map(|p| p[3]));
    }
    let coverage = settings.coverage(width, height, &alpha, progress, &stopped)?;
    drop(alpha);
    if coverage.len() != pixels.len() {
        return Err("Incomplete reveal coverage.");
    }
    output.try_reserve_exact(pixels.len()).map_err(|_| MEMORY)?;
    for (i, (&[r, g, b, a], next)) in pixels.iter().zip(coverage).enumerate() {
        if i % 1024 == 0 {
            check()?;
        }
        if !(0.0..=a).contains(&next) || ![r, g, b].iter().all(|v| v.is_finite()) {
            return Err("Invalid reveal sample.");
        }
        let weight = if a > 0. { next / a } else { 0. };
        output.push([r * weight, g * weight, b * weight, next]);
    }
    check()?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_associated_color_and_fractional_edges_only_on_the_seeded_island() {
        let settings = Reveal { seeds: vec![[0., 0.]], ..Default::default() };
        let edge = [0.75, -0.25, 0.125, 0.5];
        let pixels = [edge, edge, [0.; 4], edge];
        let end = process(&settings, 4, 1, &pixels, 1., || false).unwrap();
        assert_eq!(end, [edge, edge, [0.; 4], [0.; 4]]);
        let mid = process(&settings, 4, 1, &pixels, 0.5, || false).unwrap();
        assert!(mid[0][3] > mid[1][3]);
        assert!(process(&settings, 4, 1, &pixels, 1., || true).is_err());
        assert!(process(&settings, 4, 1, &pixels[1..], 1., || false).is_err());
        assert!(admit(4096, 2160).is_err());
    }
}
