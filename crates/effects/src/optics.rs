//! Native persistence and working-space conversion for a reviewed linear optical stack.
use crate::{Buf, EffectCtx, EffectSpec, Params, num, p, pct};
pub use craft_plugin_lab::optics::Comparison;
use craft_plugin_lab::optics::{Primaries, Stack};
use effectcraft_color::ColorSpace;
use effectcraft_keyframe::Value;
use effectcraft_project::ParamUi;
use effectcraft_raster::Px;
use rayon::prelude::*;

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
        let size = [w, b.img.height as usize];
        let scale = b.scale as f32;
        let comparison = host.and_then(|h| h.optical_comparison());
        let input = &b.img.data;
        Stack::admit(w, size[1])?;
        if input.len() != w * size[1] {
            return Err("Optical layer dimensions changed.");
        }
        if stopped() {
            return Err("Optical render cancelled.");
        }
        if ctx.env.working_linear {
            return stack.render_indexed_checked(size, scale, primaries, |i| input[i], stopped, comparison).map(Some);
        }
        // Encoded frames benefit from contiguous row conversion. Keep indexed
        // preparation for linear pixels that need no transfer function.
        let decode = |i: usize| crate::beacon::decode(space, input[i]);
        let mut result = if input.len() >= PARALLEL_PIXELS {
            // The kit consumes this same private allocation. Leave the source untouched
            // for partial Strength and in case the render is interrupted or refused.
            let mut plane = Vec::new();
            plane.try_reserve_exact(input.len()).map_err(|_| "Insufficient optical frame memory.")?;
            plane.extend_from_slice(input);
            convert(&mut plane, w, stopped, |p| crate::beacon::decode(space, p))?;
            stack.render_decoded_indexed_checked(size, scale, primaries, plane, decode, stopped, comparison)?
        } else {
            stack.render_checked(size, scale, primaries, decode, stopped, comparison)?
        };
        convert(&mut result, w, stopped, |p| crate::beacon::encode(space, p))?;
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

// Keep small preview tiles on the calling thread. The editor's existing pool
// bounds parallel work even when several layers are rendering concurrently.
const PARALLEL_PIXELS: usize = 256 * 256;

fn convert(pixels: &mut [Px], width: usize, stopped: impl Fn() -> bool + Sync, transfer: impl Fn(Px) -> Px + Sync) -> Result<(), &'static str> {
    let row = |values: &mut [Px]| {
        if stopped() {
            return Err("Optical render cancelled.");
        }
        // Titles and graphics often contain broad flat areas. A differing
        // second pixel ends the probe immediately on textured footage.
        // Compare bits, including signed zero, before reusing a transfer.
        let mut previous = None;
        for block in values.chunks_mut(16) {
            let first = block[0];
            let bits = first.map(f32::to_bits);
            if block[1..].iter().all(|p| p.map(f32::to_bits) == bits) {
                let converted = match previous {
                    Some((key, value)) if key == bits => value,
                    _ => transfer(first),
                };
                previous = Some((bits, converted));
                block.fill(converted);
            } else {
                previous = None;
                for p in block {
                    *p = transfer(*p);
                }
            }
        }
        Ok(())
    };
    if pixels.len() >= PARALLEL_PIXELS {
        pixels.par_chunks_mut(width).try_for_each(row)?;
    } else {
        pixels.chunks_mut(width).try_for_each(row)?;
    }
    if stopped() {
        return Err("Optical render cancelled.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_run_shares_one_transfer_until_the_colour_changes() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let mut pixels = [[0., 0.125, 0.5, 1.]; 129];
        for p in &mut pixels[64..] {
            p[0] = -0.;
        }
        let original = pixels;
        let calls = AtomicUsize::new(0);
        convert(
            &mut pixels,
            129,
            || false,
            |p| {
                calls.fetch_add(1, Ordering::Relaxed);
                crate::beacon::encode(ColorSpace::Srgb, p)
            },
        )
        .unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        for (got, p) in pixels.iter().zip(original) {
            assert_eq!(got.map(f32::to_bits), crate::beacon::encode(ColorSpace::Srgb, p).map(f32::to_bits));
        }
    }

    #[test]
    fn flat_blocks_share_transfers_only_for_identical_bits() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let mut pixels = [[0., 0.125, 0.5, 1.]; 35];
        pixels[31][0] = -0.;
        let original = pixels;
        let calls = AtomicUsize::new(0);
        convert(
            &mut pixels,
            35,
            || false,
            |p| {
                calls.fetch_add(1, Ordering::Relaxed);
                crate::beacon::decode(ColorSpace::Srgb, p)
            },
        )
        .unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 1 + 16 + 1);
        for (got, p) in pixels.iter().zip(original) {
            assert_eq!(got.map(f32::to_bits), crate::beacon::decode(ColorSpace::Srgb, p).map(f32::to_bits));
        }
    }

    #[test]
    fn row_conversion_matches_serial_transfer_and_honors_interruptions() {
        let w = 271;
        let source: Vec<Px> = (0..w * 253)
            .map(|i| {
                let a = [0.0, 0.125, 0.5, 1.0][i % 4];
                [i as f32 * 0.00003 * a, 0.08 * a, -0.03 * a, a]
            })
            .collect();
        for space in [ColorSpace::Srgb, ColorSpace::DisplayP3, ColorSpace::Rec2020, ColorSpace::Rec2100Pq] {
            let mut plane = source.clone();
            convert(&mut plane, w, || false, |p| crate::beacon::decode(space, p)).unwrap();
            convert(&mut plane, w, || false, |p| crate::beacon::encode(space, p)).unwrap();
            assert!(
                plane
                    .iter()
                    .zip(&source)
                    .all(|(actual, p)| actual.map(f32::to_bits) == crate::beacon::encode(space, crate::beacon::decode(space, *p)).map(f32::to_bits))
            );
            assert!(convert(&mut plane, w, || true, |_| unreachable!()).is_err());
        }
    }
}
