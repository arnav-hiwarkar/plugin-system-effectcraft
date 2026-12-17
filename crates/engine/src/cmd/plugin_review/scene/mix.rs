//! Stock full-frame solids are spatially uniform. One aligned pixel therefore
//! represents the entire frame without rendering unrelated media or expressions.
use super::{Frame, ItemKind, Layer, LayerTarget, Tick, Value, wipe};
use craft_plugin_review::field::mix::{Bounds, Mix, Mode, Plane};
use effectcraft_color::{BlendMode, ColorSpace, Conversion, blend_pixel};
use effectcraft_project::{BitDepth, Comp, HdrMode, Solid};

const PAIR: &str = "Select both solids in a standalone two-layer composition. Put the source above the backdrop.";
const COLOR: &str = "Use 32 bpc, sRGB working space, Linearize Working Space, sRGB output and Clip HDR handling.";

fn native(mode: Mode) -> BlendMode {
    match mode {
        Mode::SourceOver => BlendMode::Normal,
        Mode::Multiply => BlendMode::Multiply,
        Mode::Screen => BlendMode::Screen,
        Mode::Overlay => BlendMode::Overlay,
        Mode::Difference => BlendMode::Difference,
        Mode::Darken => BlendMode::Darken,
        Mode::Lighten => BlendMode::Lighten,
        Mode::Add => BlendMode::Add,
    }
}

struct Input<'a> {
    layer: &'a Layer,
    solid: &'a Solid,
    opacity: f64,
}

impl<'a> Input<'a> {
    fn checked(t: &'a LayerTarget, comp: &Comp, layer: &'a Layer) -> Result<Self, String> {
        let Some(Value::Scalar(opacity)) = layer.transform().and_then(|tr| tr.get("opacity")).map(|p| &p.value) else {
            return Err("Missing solid opacity.".into());
        };
        if !(0.0..=100.0).contains(opacity) {
            return Err("Choose static opacity from 0 to 100%.".into());
        }
        let solid = wipe::plain_solid(t, comp, layer, *opacity)?;
        Ok(Self { layer, solid, opacity: *opacity })
    }

    fn pixel(&self, opacity: f64) -> [f32; 4] {
        let [r, g, b] = Conversion::linearize(ColorSpace::Srgb).apply(self.solid.color);
        let a = (opacity / 100.) as f32;
        [r * a, g * a, b * a, a]
    }
}

struct Pair<'a> {
    top: Input<'a>,
    bottom: Input<'a>,
    mode: BlendMode,
    opacity: f64,
}

fn pair(t: &LayerTarget, mix: Mix) -> Result<Pair<'_>, String> {
    mix.validate()?;
    let comp = t.project.comp(t.comp).ok_or(PAIR)?;
    if comp.layers.len() != 2
        || t.layers.len() != 2
        || comp.width == 0
        || comp.height == 0
        || comp.pixel_aspect != 1.
        || t.project.item(t.comp).is_none_or(|i| i.proxy.is_some())
    {
        return Err(PAIR.into());
    }
    let top = &comp.layers[0];
    let bottom = &comp.layers[1];
    if top.id == bottom.id || !t.layers.contains(&top.id) || !t.layers.contains(&bottom.id) {
        return Err(PAIR.into());
    }
    if t.time < Tick::ZERO
        || t.time >= comp.duration
        || !top.is_active_at(t.time)
        || top.in_point < Tick::ZERO
        || top.out_point > comp.duration
        || bottom.in_point > top.in_point
        || bottom.out_point < top.out_point
    {
        return Err("Cover the whole upper layer with the backdrop. Keep the upper layer inside the composition and the playhead on it.".into());
    }
    let settings = &t.project.settings;
    if settings.bit_depth != BitDepth::Bpc32
        || settings.working_space != Some(ColorSpace::Srgb)
        || !settings.linearize
        || settings.output_space.unwrap_or(ColorSpace::Srgb) != ColorSpace::Srgb
        || settings.hdr != HdrMode::Clip
    {
        return Err(COLOR.into());
    }
    if t.project.items.values().any(|i| matches!(&i.kind, ItemKind::Comp(c) if c.layers.iter().any(|l| l.source.item()==Some(t.comp)))) {
        return Err("Use a composition that is not nested in another composition.".into());
    }
    let top = Input::checked(t, comp, top)?;
    let bottom = Input::checked(t, comp, bottom)?;
    let mode = native(mix.mode);
    let opacity = top.opacity * f64::from(mix.strength);
    if mode == BlendMode::Normal && opacity == top.opacity {
        return Err("The source already uses Normal at this opacity. Choose a blend that changes it.".into());
    }
    Ok(Pair { top, bottom, mode, opacity })
}

pub(super) fn describe(t: &LayerTarget, mix: Mix) -> Result<String, String> {
    let p = pair(t, mix)?;
    Ok(format!(
        "Composition #{} · linear sRGB · 32 bpc\nSource above · {} (#{}) · {}% → {}%\nBackdrop below · {} (#{}) · {}% · read only\nRead both solid colors. Set only the source to {} at strength {} for its full span ({:.4}–{:.4} s).",
        t.comp.0,
        p.top.layer.name,
        p.top.layer.id.0,
        p.top.opacity,
        p.opacity,
        p.bottom.layer.name,
        p.bottom.layer.id.0,
        p.bottom.opacity,
        p.mode.label(),
        mix.strength,
        p.top.layer.in_point.seconds(),
        p.top.layer.out_point.seconds()
    ))
}

pub(super) fn stage(t: &LayerTarget, mix: Mix, stop: &dyn Fn() -> bool) -> Result<wipe::Staged, String> {
    if stop() {
        return Err("Cancelled.".into());
    }
    let p = pair(t, mix)?;
    let bounds = Bounds { origin: [0, 0], size: [1, 1] };
    let b = p.bottom.pixel(p.bottom.opacity);
    let s = p.top.pixel(p.top.opacity);
    let mut result = [[0.; 4]];
    mix.process(bounds, Plane { bounds, samples: &[b] }, Plane { bounds, samples: &[s] }, None, &mut result, stop)?;
    // SDK intersection math uses f64. Refuse native f32 overflow or
    // cancellation (e.g. extreme HDR Screen) instead of approximating.
    let pixel = blend_pixel(p.mode, b, p.top.pixel(p.opacity), 0.);
    if pixel.iter().zip(result[0]).any(|(&v, expected)| !v.is_finite() || (v - expected).abs() > 8. * f32::EPSILON * expected.abs().max(1.)) {
        return Err("Native blending cannot reproduce these colors at this strength.".into());
    }
    let [r, g, b, a] = pixel;
    let rgb = if a > 0. { Conversion::delinearize(ColorSpace::Srgb).apply([r / a, g / a, b / a]) } else { [0.; 3] };
    if !rgb.into_iter().all(f32::is_finite) {
        return Err("The preview exceeds the display conversion range.".into());
    }
    let [r, g, b] = rgb;
    let swatch = [r, g, b, a].map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
    let image = wipe::Image { size: [192, 64], rgba: swatch.repeat(192 * 64) };
    let frame = Frame { seconds: t.time.seconds(), lines: vec![], particles: vec![], detail: format!("Linear premultiplied RGBA {pixel:?}") };
    if stop() {
        return Err("Cancelled.".into());
    }
    let mut project = (*t.project).clone();
    let layer = project.comp_mut(t.comp).and_then(|c| c.layer_mut(p.top.layer.id)).ok_or(PAIR)?;
    layer.blend_mode = p.mode;
    layer.props.prop_mut("transform/opacity").ok_or("Missing solid opacity.")?.value = Value::Scalar(p.opacity);
    Ok(wipe::Staged {
        project,
        frames: vec![frame],
        images: vec![image],
        summary: format!("{} · {}% source opacity · uniform sRGB swatch, clipped for display", p.mode.label(), p.opacity),
    })
}

#[cfg(test)]
mod tests;
