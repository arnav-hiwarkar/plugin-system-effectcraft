//! A normalized, cubic transition matte. The existing Linear Wipe uses a
//! Gaussian or a linear ramp, neither of which has this edge profile.
use crate::{Buf, EffectCtx, EffectSpec, num, p, slider};
use effectcraft_keyframe::Value;
use effectcraft_project::ParamUi;
use rayon::prelude::*;

pub(super) const ID: &str = "ec.transition.smoothwipe";

pub(super) fn spec() -> EffectSpec {
    crate::keying::spec(
        ID,
        "Smooth Wipe",
        "Transition",
        vec![
            p("progress", "Progress (%)", num(0.), slider(0., 100., 0., 100., 2)),
            p("slant", "Slant", num(0.), slider(-1., 1., -1., 1., 6)),
            p("softness", "Softness", num(0.1), slider(0.000001, 1., 0.000001, 1., 6)),
            p("reverse", "Reverse", Value::Bool(false), ParamUi::Checkbox),
        ],
        render,
    )
}

fn render(ctx: &EffectCtx, mut b: Buf) -> Buf {
    let progress = (ctx.params.f("progress") / 100.).clamp(0., 1.) as f32;
    let slant = ctx.params.f("slant").clamp(-1., 1.);
    let width = ctx.params.f("softness").clamp(0.000001, 1.);
    if !progress.is_finite() || !slant.is_finite() || !width.is_finite() || progress == 0. {
        return b;
    }
    let reverse = ctx.params.b("reverse");
    let (w, h) = (f64::from(b.img.width), f64::from(b.img.height));
    // Mirror x alone. Slant is measured in fractions of the canvas width
    // from top to bottom, independent of aspect ratio.
    b.img.rows_mut().for_each(|(y, row)| {
        let y = y as f64 + 0.5;
        let vertical = slant.abs() * (if slant > 0. { h - y } else { y }) / h;
        for (x, pixel) in row.iter_mut().enumerate() {
            let x = x as f64 + 0.5;
            let horizontal = (if reverse { w - x } else { x }) / w;
            let pos = (horizontal + vertical) / (1. + slant.abs());
            let t = ((f64::from(progress) * (1. + width) - pos) / width).clamp(0., 1.);
            let keep = 1.0 - (t * t * (3. - 2. * t)) as f32;
            for channel in pixel.iter_mut() {
                *channel *= keep;
            }
        }
    });
    b
}
