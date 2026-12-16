//! Beacon (Generate): a local lens light from the shared Craft plugin kit.
//!
//! The light itself is `craft_plugin_lab::beacon::Flare::apply` (core, soft halo, diffraction
//! ring and a directional streak); this module only maps Effect Controls onto it. Nothing is
//! loaded at run time: the kit is compiled in. A new Beacon is added only through its plugin
//! package, after the user enables it for one layer ([`crate::needs_consent`]); menus, search,
//! presets and `effect.apply` do not offer it. A Beacon a project already holds renders,
//! keyframes, undoes and saves like every other registry effect.
//!
//! - **Light Position** is a keyframable point. With **Search Radius** 0 the light sits exactly
//!   there; above 0 it snaps to the brightest pixel (linear luma at or above **Highlight
//!   Threshold**) within that radius, so an animated point can follow a moving highlight.
//! - **When Highlight Is Lost** chooses what happens when no pixel within the radius reaches the
//!   threshold: draw nothing (the default: the flare never claims a highlight that isn't there)
//!   or hold the light at Light Position.
//! - Sizes are layer pixels and follow the buffer's scale (preview resolution, layer scale); the
//!   point follows the buffer's offset.
//!
//! Limits, from the kit: the light adds to the colour of pixels the layer already covers and
//! never changes alpha, so it does not paint transparent areas; Size is at most 512 and Search
//! Radius at most 512 *buffer* pixels after scaling; a light whose position falls outside the
//! rendered buffer draws nothing. The kit works on associated linear light, so in a non-linear
//! working space only the window the light can reach is decoded, and only pixels it changed are
//! re-encoded.

use craft_plugin_lab::beacon::{Flare, Holdout, Refusal};
pub use craft_plugin_lab::beacon::{LightStyle, motion};
use effectcraft_color::ColorSpace;
use effectcraft_keyframe::Value;
use effectcraft_project::ParamUi;
use effectcraft_raster::Px;

use crate::{Buf, EffectCtx, EffectSpec, col, num, p, pct, popup, pt, slider};

/// Registry id of Beacon.
pub const ID: &str = "ec.generate.beacon";

/// Kit limit on the light's radius and search radius, in buffer pixels.
const MAX_REACH: f64 = 512.0;
/// Kit limit on intensity and highlight threshold (linear light).
const MAX_LEVEL: f64 = 16.0;

pub(crate) fn specs() -> Vec<EffectSpec> {
    vec![EffectSpec {
        id: ID,
        name: "Beacon",
        category: "Generate",
        params: vec![
            p("lightPosition", "Light Position", pt(0.3, 0.3), ParamUi::Point),
            p("searchRadius", "Search Radius", num(0.0), slider(0.0, MAX_REACH, 0.0, 64.0, 0)),
            p("highlightThreshold", "Highlight Threshold", num(0.8), slider(0.0, MAX_LEVEL, 0.0, 2.0, 2)),
            p("whenLost", "When Highlight Is Lost", Value::Enum(0), popup(&["Show Nothing", "Hold at Light Position"])),
            p("tint", "Tint", col(1.0, 0.86, 0.66), ParamUi::Color),
            p("intensity", "Intensity", num(1.5), slider(0.0, MAX_LEVEL, 0.0, 4.0, 2)),
            p("size", "Size", num(120.0), slider(0.5, MAX_REACH, 4.0, 400.0, 1)),
            p("streak", "Streak", num(35.0), pct()),
            p("streakAngle", "Streak Angle", num(0.0), ParamUi::Angle),
            p("ring", "Ring", num(20.0), pct()),
            p("holdoutStrength", "Holdout Strength", num(100.0), pct()),
            p("lightHoldout", "Light Holdout", Value::Str(String::new()), ParamUi::Hidden),
        ],
        render: beacon,
        gpu: false,
        float: true,
    }]
}

/// The kit's flare for these controls at buffer scale `scale`.
fn flare(ctx: &EffectCtx, scale: f64) -> Flare {
    let search = ctx.params.f("searchRadius").clamp(0.0, MAX_REACH);
    let tint = ctx.params.color("tint");
    Flare {
        // A small radius at a reduced preview still searches (at least one pixel).
        search: if search > 0.0 { (search * scale).round().clamp(1.0, MAX_REACH) as usize } else { 0 },
        threshold: ctx.params.f("highlightThreshold").clamp(0.0, MAX_LEVEL) as f32,
        radius: (ctx.params.f("size") * scale).clamp(0.5, MAX_REACH) as f32,
        intensity: ctx.params.f("intensity").clamp(0.0, MAX_LEVEL) as f32,
        color: std::array::from_fn(|i| if tint[i].is_finite() { tint[i].clamp(0.0, 1.0) } else { 0.0 }),
        streak: (ctx.params.f("streak") / 100.0).clamp(0.0, 1.0) as f32,
        angle_radians: ctx.params.f("streakAngle").rem_euclid(360.0).to_radians() as f32,
        ring: (ctx.params.f("ring") / 100.0).clamp(0.0, 1.0) as f32,
    }
}

fn beacon(ctx: &EffectCtx, mut b: Buf) -> Buf {
    let (w, h) = (b.img.width as usize, b.img.height as usize);
    let (x, y) = b.to_px(ctx.params.v2("lightPosition"));
    if w == 0 || h == 0 || !(x >= 0.0 && y >= 0.0 && x < w as f64 && y < h as f64) {
        // The light's centre is outside the rendered region: nothing to draw from.
        return b;
    }
    if ["intensity", "size", "highlightThreshold", "searchRadius"].iter().any(|id| !ctx.params.f(id).is_finite()) {
        return b;
    }
    let anchor = (x as usize, y as usize);
    let mut flare = flare(ctx, b.scale);
    let hold = ctx.params.e("whenLost") == 1;
    let encoded = ctx.params.s("lightHoldout");
    let strength = (ctx.params.f("holdoutStrength") / 100.0).clamp(0.0, 1.0) as f32;
    if !encoded.is_empty() && strength > 0.0 {
        let Ok(mask) = Holdout::decode(encoded) else { return b };
        let Ok(sample) = mask.projection(b.offset, ctx.layer_size.map(|v| v * b.scale)) else { return b };
        let space = ctx.env.working_space.unwrap_or(ColorSpace::Srgb);
        let draw = |f: &Flare, data: &mut [Px]| {
            f.apply_projected(
                w,
                data,
                anchor,
                |x, y| 1.0 - strength * (1.0 - sample(x, y)),
                |p| if ctx.env.working_linear { p } else { decode(space, p) },
                |p| if ctx.env.working_linear { p } else { encode(space, p) },
            )
        };
        if matches!(draw(&flare, &mut b.img.data), Err(Refusal::Lost)) && hold {
            flare.search = 0;
            let _ = draw(&flare, &mut b.img.data);
        }
        return b;
    }
    if ctx.env.working_linear {
        // A refusal writes nothing: the layer passes through unchanged.
        let _ = light(&mut flare, w, &mut b.img.data, anchor, hold);
        return b;
    }
    let space = ctx.env.working_space.unwrap_or(ColorSpace::Srgb);
    let draw = |flare: &Flare, data: &mut [Px]| flare.apply_encoded(w, data, None, anchor, |px| decode(space, px), |px| encode(space, px));
    if matches!(draw(&flare, &mut b.img.data), Err(Refusal::Lost)) && hold {
        flare.search = 0;
        let _ = draw(&flare, &mut b.img.data);
    }
    b
}

/// Apply the kit's light at `anchor`. A lost highlight draws nothing, or with `hold` places the
/// light at `anchor` itself.
fn light(flare: &mut Flare, width: usize, frame: &mut [Px], anchor: (usize, usize), hold: bool) -> Result<(usize, usize), Refusal> {
    match flare.apply(width, frame, None, anchor) {
        Err(Refusal::Lost) if hold => {
            flare.search = 0;
            flare.apply(width, frame, None, anchor)
        }
        other => other,
    }
}

/// Associated encoded pixel → associated linear light (alpha unchanged).
pub(super) fn decode(space: ColorSpace, px: Px) -> Px {
    transfer(px, |v| space.decode(v))
}

/// Associated linear light → associated encoded pixel (alpha unchanged).
pub(super) fn encode(space: ColorSpace, px: Px) -> Px {
    transfer(px, |v| space.encode(v))
}

fn transfer(px: Px, curve: impl Fn(f32) -> f32) -> Px {
    let a = px[3];
    if a <= 0.0 {
        return px;
    }
    let red = curve(px[0] / a) * a;
    if px[0].to_bits() == px[1].to_bits() && px[0].to_bits() == px[2].to_bits() {
        return [red, red, red, a];
    }
    [red, curve(px[1] / a) * a, curve(px[2] / a) * a, a]
}

#[cfg(test)]
mod tests {
    use effectcraft_raster::Image;

    use super::*;
    use crate::{EffectEnv, Params};

    #[test]
    fn neutral_transfers_match_independent_channels_bit_for_bit() {
        for space in [
            ColorSpace::Srgb,
            ColorSpace::Rec709,
            ColorSpace::DisplayP3,
            ColorSpace::Rec2020,
            ColorSpace::Rec2100Pq,
            ColorSpace::Rec2100Hlg,
            ColorSpace::AcesCg,
        ] {
            for px in [[0., -0., 0., 1.], [-0., -0., -0., 0.5], [0.25; 4], [2., 2., 2., 0.125], [-0.1, -0.1, -0.1, 1.], [1., 0., 0.5, 0.]] {
                let a = px[3];
                for (actual, linear) in [(decode(space, px), true), (encode(space, px), false)] {
                    let mut expected = px;
                    if a > 0.0 {
                        for value in &mut expected[..3] {
                            *value = if linear { space.decode(*value / a) } else { space.encode(*value / a) } * a;
                        }
                    }
                    assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits));
                }
            }
        }
    }

    fn params(over: &[(&str, Value)]) -> Params {
        let mut values: std::collections::HashMap<String, Value> = specs()[0].params.iter().map(|s| (s.id.to_string(), s.default.clone())).collect();
        for (k, v) in over {
            values.insert(k.to_string(), v.clone());
        }
        Params { values }
    }

    fn render(params: &Params, img: Image, linear: bool) -> Image {
        let ctx = EffectCtx {
            params,
            time: 0.0,
            layer_size: [img.width as f64, img.height as f64],
            seed: 0,
            adjustment: false,
            env: EffectEnv { working_linear: linear, ..Default::default() },
        };
        (crate::find("ec.generate.beacon").expect("registered").render)(&ctx, Buf { img, offset: [0.0, 0.0], scale: 1.0 }).img
    }

    fn grey(w: u32, h: u32) -> Image {
        let mut img = Image::new(w, h);
        img.data.iter_mut().for_each(|p| *p = [0.1, 0.1, 0.1, 1.0]);
        img
    }

    #[test]
    fn lights_around_the_point_and_keeps_alpha() {
        let mut src = grey(64, 64);
        src.data[0] = [0.0; 4];
        let at = |x: f64, y: f64| Value::Vec2([x, y]);
        let out = render(&params(&[("lightPosition", at(32.0, 32.0)), ("size", num(20.0)), ("streak", num(0.0))]), src.clone(), true);
        let centre = out.data[32 * 64 + 32];
        assert!(centre[0] > src.data[32 * 64 + 32][0], "brighter at the light");
        assert_eq!(out.data[63], src.data[63], "far corner untouched");
        assert!(out.data.iter().zip(&src.data).all(|(o, s)| o[3] == s[3]), "alpha intact");
        assert_eq!(out.data[0], [0.0; 4], "transparent pixels stay transparent");
    }

    #[test]
    fn lost_highlight_draws_nothing_unless_held() {
        let src = grey(48, 48);
        let at = Value::Vec2([24.0, 24.0]);
        let lost = params(&[("lightPosition", at.clone()), ("searchRadius", num(6.0))]);
        assert_eq!(render(&lost, src.clone(), true).data, src.data, "no highlight, no flare");
        let held = params(&[("lightPosition", at), ("searchRadius", num(6.0)), ("whenLost", Value::Enum(1))]);
        assert_ne!(render(&held, src.clone(), true).data, src.data, "held at the point");
    }

    #[test]
    fn search_snaps_to_the_nearby_highlight() {
        let mut src = grey(48, 48);
        src.data[20 * 48 + 28] = [3.0, 3.0, 3.0, 1.0];
        let p = params(&[("lightPosition", Value::Vec2([24.0, 24.0])), ("searchRadius", num(8.0)), ("size", num(4.0)), ("streak", num(0.0))]);
        let out = render(&p, src.clone(), true);
        let gain = |i: usize| out.data[i][1] - src.data[i][1];
        assert!(gain(20 * 48 + 29) > gain(24 * 48 + 25), "light centred on the highlight, not the point");
    }

    #[test]
    fn non_linear_in_place_matches_the_whole_frame() {
        let mut src = grey(160, 120);
        src.data[50 * 160 + 90] = [0.9, 0.9, 0.9, 1.0];
        let p = params(&[("lightPosition", Value::Vec2([80.0, 60.0])), ("searchRadius", num(20.0)), ("highlightThreshold", num(0.5)), ("size", num(12.0))]);
        let windowed = render(&p, src.clone(), false);
        let ctx = EffectCtx { params: &p, time: 0.0, layer_size: [160.0, 120.0], seed: 0, adjustment: false, env: EffectEnv::default() };
        let mut flare = flare(&ctx, 1.0);
        let space = ColorSpace::Srgb;
        let mut whole: Vec<Px> = src.data.iter().map(|&px| decode(space, px)).collect();
        light(&mut flare, 160, &mut whole, (80, 60), false).unwrap();
        let expected: Vec<Px> = src.data.iter().zip(&whole).map(|(px, lit)| if decode(space, *px) != *lit { encode(space, *lit) } else { *px }).collect();
        assert_ne!(windowed.data, src.data, "the light drew");
        assert_eq!(windowed.data, expected, "in-place conversion equals the whole-frame copy");
    }

    #[test]
    fn non_linear_space_changes_only_lit_pixels() {
        let src = grey(64, 64);
        let out = render(&params(&[("lightPosition", Value::Vec2([10.0, 10.0])), ("size", num(6.0)), ("streak", num(0.0))]), src.clone(), false);
        assert_eq!(out.data[63 * 64 + 63], src.data[63 * 64 + 63], "unlit pixel written back bit-exact");
        assert!(out.data[10 * 64 + 10][0] > src.data[10 * 64 + 10][0]);
    }
}
