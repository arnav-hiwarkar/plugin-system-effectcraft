//! Native persistence and working-space conversion for a reviewed linear optical stack.
use crate::{Buf, EffectCtx, EffectSpec, Params, num, p, pct};
pub use craft_plugin_lab::optics::Comparison;
use craft_plugin_lab::optics::{Primaries, Stack};
use effectcraft_color::ColorSpace;
use effectcraft_keyframe::Value;
use effectcraft_project::ParamUi;

pub const ID: &str = "ec.color.optics";

pub fn admit(settings: &effectcraft_project::ProjectSettings, adjustment: bool, size: [f64; 2]) -> Result<(), &'static str> {
    if adjustment {
        return Err("Optics needs one source layer. Adjustment layers would read the composite underneath.");
    }
    if settings.color_engine == effectcraft_project::ColorEngine::Ocio || settings.working_space == Some(ColorSpace::Aces2065) {
        return Err("Optics requires built-in working primaries other than ACES2065-1.");
    }
    Stack::admit(size[0].ceil() as usize, size[1].ceil() as usize)
}

pub(crate) fn spec() -> EffectSpec {
    EffectSpec {
        id: ID,
        name: "Optical Stack",
        category: "Color Correction",
        params: vec![p("mix", "Strength", num(100.0), pct()), p("stack", "Reviewed passes", Value::Str(String::new()), ParamUi::Hidden)],
        render,
        gpu: false,
        float: true,
    }
}

fn parse(params: &Params) -> Result<Stack, &'static str> {
    let data = params.s("stack");
    if data.len() > 4096 {
        return Err("The saved optical stack is too large.");
    }
    let stack: Stack = serde_json::from_str(data).map_err(|_| "Cannot read the saved optical stack.")?;
    stack.with_strength((params.f("mix") / 100.0).clamp(0.0, 1.0) as f32)
}

pub(crate) fn warning(params: &Params) -> Option<String> {
    parse(params).err().map(str::to_owned)
}

fn render(ctx: &EffectCtx, mut b: Buf) -> Buf {
    let host = ctx.env.host;
    let draw = || -> Result<Option<Vec<[f32; 4]>>, &'static str> {
        if ctx.adjustment {
            return Err("Optics cannot sample an adjustment layer.");
        }
        let stack = parse(ctx.params)?;
        if stack.strength() == 0.0 || b.img.data.is_empty() {
            return Ok(None);
        }
        let space = ctx.env.working_space.unwrap_or(ColorSpace::Srgb);
        let primaries = match space {
            ColorSpace::Srgb | ColorSpace::Rec709 => Primaries::Rec709,
            ColorSpace::DisplayP3 => Primaries::DisplayP3,
            ColorSpace::Rec2020 | ColorSpace::Rec2100Pq | ColorSpace::Rec2100Hlg => Primaries::Rec2020,
            ColorSpace::AcesCg => Primaries::AcesCg,
            ColorSpace::Aces2065 => return Err("Optics does not support AP0 primaries."),
        };
        let stopped = || host.is_some_and(|h| h.render_stopped());
        let w = b.img.width as usize;
        let mut result = stack.render_checked(
            [w, b.img.height as usize],
            b.scale as f32,
            primaries,
            |i| {
                let p = b.img.data[i];
                if ctx.env.working_linear { p } else { crate::beacon::decode(space, p) }
            },
            stopped,
            host.and_then(|h| h.optical_comparison()),
        )?;
        if !ctx.env.working_linear {
            for row in result.chunks_exact_mut(w) {
                if stopped() {
                    return Err("Optical render cancelled.");
                }
                for p in row {
                    *p = crate::beacon::encode(space, *p);
                }
            }
        }
        Ok(Some(result))
    };
    match draw() {
        Ok(Some(pixels)) => b.img.data = pixels,
        Ok(None) => {}
        Err(reason) => {
            if let Some(host) = host {
                host.effect_refused(reason);
            }
        }
    }
    b
}
