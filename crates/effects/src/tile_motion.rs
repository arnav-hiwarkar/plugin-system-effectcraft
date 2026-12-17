use crate::{Buf, EffectCtx, EffectSpec, Params, num, p, pct};
use craft_plugin_lab::pattern::Motion;
use effectcraft_color::ColorSpace;
use effectcraft_keyframe::Value;
use effectcraft_project::ParamUi;

pub const ID: &str = "ec.generate.tilemotion";

pub(crate) fn spec() -> EffectSpec {
    EffectSpec {
        id: ID,
        name: "Looping Texture",
        category: "Generate",
        params: vec![p("phase", "Phase", num(0.), pct()), p("motion", "Texture settings", Value::Str(String::new()), ParamUi::Hidden)],
        render,
        gpu: false,
        float: true,
    }
}

fn recipe(text: &str) -> Result<Motion, &'static str> {
    if text.len() > 2048 {
        return Err("Saved texture settings are too large.");
    }
    let motion: Motion = serde_json::from_str(text).map_err(|_| "Cannot read saved texture settings.")?;
    motion.validate()?;
    Ok(motion)
}

pub fn supports_recipe(value: &Value) -> bool {
    matches!(value, Value::Str(text) if recipe(text).is_ok())
}

fn parse(params: &Params) -> Result<(Motion, f64), &'static str> {
    let motion = recipe(params.s("motion"))?;
    let Some(Value::Scalar(phase)) = params.get("phase") else { return Err("Missing texture Phase.") };
    if !phase.is_finite() {
        return Err("Texture Phase must be finite.");
    }
    Ok((motion, phase.clamp(0., 100.) / 100.))
}

pub(crate) fn warning(params: &Params) -> Option<String> {
    parse(params).err().map(str::to_owned)
}

fn render(ctx: &EffectCtx, mut buf: Buf) -> Buf {
    let host = ctx.env.host;
    let stopped = || host.is_some_and(|h| h.render_stopped());
    let draw = || {
        let (motion, phase) = parse(ctx.params)?;
        let space = ctx.env.working_space.unwrap_or(ColorSpace::Srgb);
        let frame = ctx.time * ctx.env.frame_rate + phase * f64::from(motion.frames);
        let img = &buf.img;
        let count = u64::from(img.width) * u64::from(img.height);
        if ctx.adjustment
            || !matches!(space, ColorSpace::Srgb | ColorSpace::Rec709)
            || !frame.is_finite()
            || ctx.env.frame_rate <= 0.
            || !buf.scale.is_finite()
            || buf.scale <= 0.
            || !(1..=8_847_360).contains(&count)
            || count != img.data.len() as u64
        {
            return Err("Unsupported texture layer, frame rate or buffer size.");
        }
        let tile = motion.prepare(stopped)?;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(img.data.len()).map_err(|_| "Insufficient texture frame memory.")?;
        let center = |i: usize, axis: usize| (i as f64 + 0.5 - buf.offset[axis]) / buf.scale - 0.5;
        for y in 0..img.height as usize {
            let v = center(y, 1);
            for x in 0..img.width as usize {
                if x.is_multiple_of(1024) && stopped() {
                    return Err("Texture cancelled.");
                }
                let [r, g, b, a] = tile.sample_linear(frame, [center(x, 0), v]);
                let channel = |value| if ctx.env.working_linear { value * a } else { space.encode(value) * a };
                pixels.push([channel(r), channel(g), channel(b), a]);
            }
        }
        Ok(pixels)
    };
    match draw() {
        Ok(data) => buf.img.data = data,
        Err(reason) => {
            if let Some(host) = host {
                host.effect_refused(reason);
            }
        }
    }
    buf
}
