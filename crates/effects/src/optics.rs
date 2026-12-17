//! Native persistence and working-space conversion for a reviewed linear optical stack.
use crate::{Buf, EffectCtx, EffectSpec, Params, col, num, p, pct, slider};
pub use craft_plugin_lab::optics::{BLOOM_WGSL, BloomPass, Comparison, ScanPattern};
use craft_plugin_lab::optics::{Primaries, Stack};
use effectcraft_color::ColorSpace;
use effectcraft_keyframe::Value;
use effectcraft_project::{ParamUi, PropGroup, Property, build::Ids};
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

/// Add native keyframable controls only for light passes in the reviewed stack.
/// Pass numbers follow the full optical stack, including non-glow operations.
pub fn add_light_controls(group: &mut PropGroup, ids: &mut Ids<'_>, stack: &Stack) {
    for (index, pass) in stack.passes().iter().enumerate() {
        let Some(light) = pass.glow() else { continue };
        let n = index + 1;
        let mut add = |key: &str, label: &str, initial: Value, ui| {
            let prop = Property::new(ids.alloc(), &format!("glow{n}{key}"), &format!("Glow {n} · {label}"), initial).with_ui(ui);
            group.children.push(prop.into());
        };
        add("Gain", "Gain", num(f64::from(light.gain)), slider(0., 8., 0., 4., 3));
        add("Radius", "Radius", num(f64::from(light.radius)), slider(1., 96., 1., 96., 0));
        add("Threshold", "Threshold", num(f64::from(light.threshold)), slider(0., 16., 0., 2., 3));
        add("Knee", "Soft knee", num(f64::from(light.knee)), slider(0., 4., 0., 1., 3));
        let [r, g, b] = light.tint.map(f64::from);
        add("Tint", "Tint", col(r, g, b), ParamUi::Color);
    }
}

fn animate_light(stack: &mut Stack, params: &Params) -> Result<(), &'static str> {
    for index in 0..stack.passes().len() {
        let Some(mut light) = stack.passes()[index].glow() else { continue };
        let n = index + 1;
        let key = format!("glow{n}Gain");
        if params.get(&key).is_none() {
            continue;
        }
        let read = |suffix: &str, min: f64, max: f64| {
            let Some(Value::Scalar(value)) = params.get(&format!("glow{n}{suffix}")) else {
                return Err("Missing native glow control.");
            };
            if !value.is_finite() {
                return Err("Glow controls must be finite.");
            }
            Ok(value.clamp(min, max))
        };
        light.gain = read("Gain", 0., 8.)? as f32;
        light.radius = read("Radius", 1., 96.)?.round() as u8;
        light.threshold = read("Threshold", 0., 16.)? as f32;
        light.knee = read("Knee", 0., 4.)? as f32;
        let Some(Value::Color([r, g, b, _])) = params.get(&format!("glow{n}Tint")) else {
            return Err("Missing native glow tint.");
        };
        light.tint = [*r, *g, *b].map(|v| v.clamp(0., 1.) as f32);
        stack.set_glow(index, light)?;
    }
    Ok(())
}

fn parse(params: &Params) -> Result<Stack, &'static str> {
    let data = params.s("stack");
    if data.len() > 4096 {
        return Err("The saved optical stack is too large.");
    }
    let stack: Stack = serde_json::from_str(data).map_err(|_| "Cannot read the saved optical stack.")?;
    let mut stack = stack.with_strength((params.f("mix") / 100.0).clamp(0.0, 1.0) as f32)?;
    animate_light(&mut stack, params)?;
    Ok(stack)
}

fn working_primaries(space: ColorSpace) -> Result<Primaries, &'static str> {
    Ok(match space {
        ColorSpace::Srgb | ColorSpace::Rec709 => Primaries::Rec709,
        ColorSpace::DisplayP3 => Primaries::DisplayP3,
        ColorSpace::Rec2020 | ColorSpace::Rec2100Pq | ColorSpace::Rec2100Hlg => Primaries::Rec2020,
        ColorSpace::AcesCg => Primaries::AcesCg,
        ColorSpace::Aces2065 => return Err("Optics does not support AP0 primaries."),
    })
}

/// Complete plans whose inputs and intermediate samples can stay on one device.
pub enum Resident {
    Screen(Vec<ScanPattern>),
    Bloom(Vec<BloomPass>),
}

/// The preview comparison and adjustment paths need their own diagnostics.
pub fn resident(ctx: &EffectCtx, size: [usize; 2], scale: f32) -> Option<Resident> {
    if !ctx.env.working_linear || ctx.adjustment || ctx.env.host.is_some_and(|h| h.render_stopped() || h.optical_comparison().is_some()) {
        return None;
    }
    let k = working_primaries(ctx.env.working_space.unwrap_or(ColorSpace::Srgb)).ok()?;
    let stack = parse(ctx.params).ok()?;
    if let Some(patterns) = stack.screen_patterns(size, scale).ok()? {
        return Some(Resident::Screen(patterns));
    }
    stack.bloom_passes(size, scale, k).ok()?.map(Resident::Bloom)
}

pub(crate) fn warning(params: &Params) -> Option<String> {
    parse(params).err().map(str::to_owned)
}

/// Native renderer-owned reuse. The caller supplies a key for every input except Strength.
pub trait OpticalPlanes: Sync {
    fn lookup(&self, key: u64) -> Option<std::sync::Arc<Buf>>;
    fn retain(&self, key: u64, result: std::sync::Arc<Buf>);
}

fn mixed_plane(ctx: &EffectCtx, source: &Buf, stack: &Stack, primaries: Primaries, space: ColorSpace) -> Option<Result<Vec<Px>, &'static str>> {
    let host = ctx.env.host?;
    if stack.strength() == 1. || host.optical_comparison().is_some() || source.img.data.len() < PARALLEL_PIXELS {
        return None;
    }
    let full = stack.clone().with_strength(1.).ok()?;
    let (cache, key) = host.optical_slot(source, &serde_json::to_string(&full).ok()?)?;
    let stopped = || host.render_stopped();
    let image = &source.img;
    let width = image.width as usize;
    let run = || {
        let mut original = Vec::new();
        original.try_reserve_exact(image.data.len()).map_err(|_| "Insufficient optical frame memory.")?;
        original.extend_from_slice(&image.data);
        if !ctx.env.working_linear {
            convert(&mut original, width, stopped, |p| crate::beacon::decode(space, p))?;
        }
        let found = cache.lookup(key).filter(|b| b.img.width == image.width && b.img.height == image.height);
        let missing = found.is_none();
        let full_plane = if let Some(hit) = found {
            hit
        } else {
            let data = full.render_indexed_checked([width, image.height as usize], source.scale as f32, primaries, |i| original[i], stopped, None)?;
            std::sync::Arc::new(Buf {
                img: effectcraft_raster::Image { width: image.width, height: image.height, data },
                offset: source.offset,
                scale: source.scale,
            })
        };
        stack.mix_rendered(&mut original, &full_plane.img.data, stopped)?;
        if !ctx.env.working_linear {
            convert(&mut original, width, stopped, |p| crate::beacon::encode(space, p))?;
        }
        if missing && !stopped() {
            cache.retain(key, full_plane);
        }
        Ok(original)
    };
    Some(run())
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
        let primaries = working_primaries(space)?;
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
        if let Some(result) = mixed_plane(ctx, &b, &stack, primaries, space) {
            return result.map(Some);
        }
        if ctx.env.working_linear {
            return stack.render_indexed_checked(size, scale, primaries, |i| input[i], stopped, comparison).map(Some);
        }
        let decode = |i: usize| crate::beacon::decode(space, input[i]);
        let mut result = if let Some(table) = ByteDecode::for_plane(input, space) {
            let read = |i: usize| table.get(input[i]).unwrap_or_else(|| decode(i));
            stack.render_indexed_checked(size, scale, primaries, read, stopped, comparison)?
        } else if input.len() >= PARALLEL_PIXELS {
            // The kit consumes this same private allocation. Leave the source untouched
            // for partial Strength and in case the render is interrupted or refused.
            let mut plane = Vec::new();
            plane.try_reserve_exact(input.len()).map_err(|_| "Insufficient optical frame memory.")?;
            plane.extend_from_slice(input);
            let transfer = |p| crate::beacon::decode(space, p);
            let flat = decode_plane(&mut plane, w, stack.strength() != 1.0, stopped, transfer)?;
            let original = |i: usize| flat.get(i / BLOCK).copied().flatten().unwrap_or_else(|| decode(i));
            stack.render_decoded_indexed_checked(size, scale, primaries, (plane, original), stopped, comparison)?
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
const BLOCK: usize = 16;

struct ByteDecode([(u32, f32); 256]);

impl ByteDecode {
    fn for_plane(input: &[Px], space: ColorSpace) -> Option<Self> {
        const SAMPLES: usize = 64;
        if input.len() < 262_144 || rayon::current_num_threads() == 1 {
            return None;
        }
        let table = Self(std::array::from_fn(|i| {
            let encoded = i as f32 * (1.0 / 255.0);
            (encoded.to_bits(), space.decode(encoded))
        }));
        let dense = input
            .chunks_exact(BLOCK)
            .step_by(input.len() / BLOCK / SAMPLES)
            .take(SAMPLES)
            .filter(|block| table.get(block[0]).is_some() && block[0] != block[BLOCK - 1])
            .count();
        (dense >= SAMPLES / 2).then_some(table)
    }

    fn get(&self, [r, g, b, a]: Px) -> Option<Px> {
        if a != 1.0 {
            return None;
        }
        let channel = |v: f32| {
            let (bits, linear) = self.0[(v * 255.0 + 0.5) as u8 as usize];
            (bits == v.to_bits()).then_some(linear)
        };
        Some([channel(r)?, channel(g)?, channel(b)?, a])
    }
}

fn decode_plane(
    plane: &mut [Px],
    width: usize,
    partial: bool,
    stopped: impl Fn() -> bool + Sync,
    transfer: impl Fn(Px) -> Px + Sync,
) -> Result<Vec<Option<Px>>, &'static str> {
    const BATCH: usize = 256;
    let mut flat = Vec::new();
    let count = plane.len().div_ceil(BLOCK);
    if !partial || flat.try_reserve_exact(count).is_err() {
        convert(plane, width, stopped, transfer)?;
        return Ok(flat);
    }
    flat.resize(count, None);
    plane.par_chunks_mut(BATCH * BLOCK).zip_eq(flat.par_chunks_mut(BATCH)).try_for_each(|(pixels, entries)| {
        if stopped() {
            return Err("Optical render cancelled.");
        }
        convert_blocks(pixels, &transfer, |i, pixel| entries[i] = Some(pixel));
        Ok(())
    })?;
    if stopped() {
        return Err("Optical render cancelled.");
    }
    Ok(flat)
}

fn convert(pixels: &mut [Px], width: usize, stopped: impl Fn() -> bool + Sync, transfer: impl Fn(Px) -> Px + Sync) -> Result<(), &'static str> {
    let row = |values: &mut [Px]| {
        if stopped() {
            return Err("Optical render cancelled.");
        }
        convert_blocks(values, &transfer, |_, _| {});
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

fn convert_blocks(values: &mut [Px], transfer: impl Fn(Px) -> Px, mut flat: impl FnMut(usize, Px)) {
    let mut previous = None;
    for (i, block) in values.chunks_mut(BLOCK).enumerate() {
        let first = block[0];
        let bits = first.map(f32::to_bits);
        if block[1..].iter().all(|p| p.map(f32::to_bits) == bits) {
            let converted = match previous {
                Some((key, value)) if key == bits => value,
                _ => transfer(first),
            };
            previous = Some((bits, converted));
            flat(i, converted);
            block.fill(converted);
        } else {
            previous = None;
            for p in block {
                *p = transfer(*p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optical_byte_decode_checks_every_channel_before_reuse() {
        let byte = |i: usize| (i % 256) as f32 * (1.0 / 255.0);
        let mut input: Vec<Px> = (0..513 * 513).map(|i| [byte(i), byte(i * 7), byte(i * 13), 1.]).collect();
        for (i, p) in [[-0., 0., 0., 1.], [0., 1.5, 0., 1.], [0., 0., byte(9).next_up(), 1.], [0., 0., 0., 0.5]].into_iter().enumerate() {
            input[4095 + i] = p;
        }
        let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
        pool.install(|| {
            for space in ColorSpace::ALL {
                let table = ByteDecode::for_plane(&input, space).unwrap();
                for &p in &input[..256] {
                    assert_eq!(table.get(p).unwrap().map(f32::to_bits), crate::beacon::decode(space, p).map(f32::to_bits));
                }
                assert!(input[4095..4099].iter().all(|&p| table.get(p).is_none()));
            }
            let stack = r#"{"plan":{"version":3,"passes":[{"Raster":{"lines":47,"depth":0.4,"phase":0.2,"gain":1.3}}]},"contrast":1.2,"saturation":0.7,"strength":1.0}"#;
            let params = Params { values: [("mix".into(), num(37.5)), ("stack".into(), Value::Str(stack.into()))].into() };
            let ctx = EffectCtx { params: &params, time: 0.0, layer_size: [513.0; 2], seed: 0, adjustment: false, env: Default::default() };
            let img = effectcraft_raster::Image { width: 513, height: 513, data: input.clone() };
            let actual = (spec().render)(&ctx, Buf { img, offset: [0.0; 2], scale: 1.0 });
            let expected = parse(&params).unwrap().render(513, 513, 1.0, Primaries::Rec709, |i| crate::beacon::decode(ColorSpace::Srgb, input[i]), || false).unwrap();
            assert_eq!(actual.img.data.len(), expected.len());
            for (got, linear) in actual.img.data.iter().zip(expected) {
                assert_eq!(got.map(f32::to_bits), crate::beacon::encode(ColorSpace::Srgb, linear).map(f32::to_bits));
            }
        });
    }

    #[test]
    fn partial_strength_matches_decoding_each_original_even_across_rows_and_batches() {
        let stack =
            r#"{"plan":{"version":3,"passes":[{"Raster":{"lines":47,"depth":0.4,"phase":0.2,"gain":1.3}}]},"contrast":1.2,"saturation":0.7,"strength":1.0}"#;
        let mut img = effectcraft_raster::Image::new(513, 513);
        for (i, p) in img.data.iter_mut().enumerate() {
            *p = match (i / 513 + i / 65) % 3 {
                0 => [0.8, 0.3, 0.15, 0.5],
                1 => [0.2, 0.1, -0.03, 1.0],
                _ => [0.0; 4],
            };
        }
        for mix in [17.5, 81.25] {
            img.data[4096][1] += 0.01;
            let params = Params { values: [("mix".into(), num(mix)), ("stack".into(), Value::Str(stack.into()))].into() };
            let ctx = EffectCtx { params: &params, time: 0.0, layer_size: [513.0; 2], seed: 0, adjustment: false, env: Default::default() };
            let actual = (spec().render)(&ctx, Buf { img: img.clone(), offset: [0.0; 2], scale: 1.0 });
            let expected =
                parse(&params).unwrap().render(513, 513, 1.0, Primaries::Rec709, |i| crate::beacon::decode(ColorSpace::Srgb, img.data[i]), || false).unwrap();
            assert_ne!(actual.img.data, img.data);
            assert_eq!(actual.img.data.len(), expected.len());
            for (got, linear) in actual.img.data.iter().zip(expected) {
                assert_eq!(got.map(f32::to_bits), crate::beacon::encode(ColorSpace::Srgb, linear).map(f32::to_bits));
            }
        }
    }

    #[test]
    fn blend_reuses_only_exact_flat_blocks_and_discards_interrupted_work() {
        let mut pixels = [[0., 0.125, 0.5, 1.]; 35];
        pixels[31][0] = -0.;
        let decode = |p| crate::beacon::decode(ColorSpace::Srgb, p);
        let flat = decode_plane(&mut pixels, 35, true, || false, decode).unwrap();
        assert_eq!(flat, [Some(pixels[0]), None, Some(pixels[34])]);
        assert!(decode_plane(&mut pixels, 35, true, || true, |_| unreachable!()).is_err());
        assert!(decode_plane(&mut pixels, 35, false, || false, decode).unwrap().is_empty());
    }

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
