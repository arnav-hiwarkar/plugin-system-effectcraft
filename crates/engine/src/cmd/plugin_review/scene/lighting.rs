use super::{Command, Frame, ItemKind, LayerSource, LayerTarget, Project, Tick, Value, wipe};
use effectcraft_color::ColorSpace;
use effectcraft_project::{LightKind, Renderer, Switches, build};
use effectcraft_render::{Backend, NoFootage, RenderOpts};

const SCOPE: &str =
    "Select the only layer in a standalone square-pixel Advanced 3D composition. Use a native primitive or embedded mesh without proxies or other lights.";
const STATIC: &str = "Use visible unlocked static geometry with Accepts Lights on, no keys, expressions, matte, parent or shadow-only settings.";

pub(super) fn describe(t: &LayerTarget, command: &Command) -> Result<String, String> {
    let Command::Lighting { key, fill, rim, tint, gloss } = command else {
        return Err(SCOPE.into());
    };
    let c = t.project.comp(t.comp).ok_or(SCOPE)?;
    let [l] = c.layers.as_slice() else {
        return Err(SCOPE.into());
    };
    if t.layers.as_ref() != [l.id]
        || t.layer != l.id
        || c.renderer != Renderer::Advanced3D
        || c.pixel_aspect != 1.
        || c.width == 0
        || c.height == 0
        || t.project.item(t.comp).is_none_or(|i| i.proxy.is_some())
        || t.project.items.values().any(|i| matches!(&i.kind, ItemKind::Comp(other) if other.layers.iter().any(|layer| layer.source.item()==Some(t.comp))))
    {
        return Err(SCOPE.into());
    }
    let geometry = match &l.source {
        LayerSource::Primitive { kind } => kind.label().to_string(),
        LayerSource::Mesh { geometry } if geometry.triangles().len() <= 32768 => {
            format!("embedded mesh · {} triangles", geometry.triangles().len())
        }
        _ => return Err(format!("{SCOPE} Mesh limit 32,768 triangles.")),
    };
    if t.time < Tick::ZERO || t.time >= c.duration || !l.is_active_at(t.time) || l.in_point < Tick::ZERO || l.out_point > c.duration {
        return Err("Keep the layer inside the composition and the playhead on the layer.".into());
    }
    let pipe = effectcraft_render::color::Pipe::of(&t.project.settings);
    if pipe.space.unwrap_or(ColorSpace::Srgb) != ColorSpace::Srgb || pipe.out != ColorSpace::Srgb || pipe.gamma24 {
        return Err("Use sRGB working and output spaces or default unmanaged color.".into());
    }
    if l.switches != (Switches { three_d: true, ..Default::default() })
        || l.props.prop("transform/positionX").is_some()
        || l.parent.is_some()
        || l.track_matte.is_some()
        || l.environment
        || l.environment_background
        || l.flow.is_some()
        || !l.props.enabled
        || l.props.children.len() != 3
    {
        return Err(STATIC.into());
    }
    for name in ["transform", "geometryOptions", "materialOptions"] {
        let group = l.props.sub(name).ok_or(STATIC)?;
        if !group.enabled
            || group.groups().next().is_some()
            || group.props().any(|p| {
                !p.keys.is_empty() || p.expr.is_some() || matches!(p.match_id.as_str(), "segments" | "rings") && !(3.0..=128.0).contains(&p.value.as_f64())
            })
        {
            return Err("Use static properties and at most 128 segments and rings.".into());
        }
    }
    let material = l.props.sub("materialOptions").ok_or(STATIC)?;
    let get = |name: &str| material.get(name).map(|p| &p.value);
    if get("acceptsLights") != Some(&Value::Bool(true))
        || matches!(get("castsShadows"), Some(Value::Enum(2)))
        || matches!(get("acceptsShadows"), Some(Value::Enum(2)))
    {
        return Err(STATIC.into());
    }
    let (Some(Value::Color(old)), Some(Value::Scalar(rough))) = (get("baseColor"), get("roughness")) else {
        return Err(STATIC.into());
    };
    Ok(format!(
        "Composition #{} · {} (#{}) · {geometry} · {:.3}–{:.3} s\nReplace only this instance’s Base Color {old:?} with sRGB {tint:?} and Roughness {rough}% with {}% (gloss {gloss}%).\nAdd three white point lights around the object for its span. Key {key}% upper left, Fill {fill}% right, Rim {rim}% behind. They light the whole composition, including future 3D layers. No other layers are present.",
        t.comp.0,
        l.name,
        l.id.0,
        l.in_point.seconds(),
        l.out_point.seconds(),
        100. - f64::from(*gloss)
    ))
}

fn image(project: &Project, t: &LayerTarget, stop: &dyn Fn() -> bool) -> Result<wipe::Image, String> {
    let c = project.comp(t.comp).ok_or(SCOPE)?;
    let scale = (288. / f64::from(c.width)).min(162. / f64::from(c.height)).min(1.);
    let opts = RenderOpts { scale, backend: Backend::Cpu, ..Default::default() };
    if stop() {
        return Err("Cancelled.".into());
    }
    let img = effectcraft_render::Renderer::new(project, &NoFootage, opts).comp_frame_checked(t.comp, t.time)?;
    let mut rgba = Vec::with_capacity(img.data.len() * 4);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    for chunk in img.data.chunks(512) {
        if stop() {
            return Err("Cancelled.".into());
        }
        for &[r, g, b, a] in chunk {
            rgba.extend([r, g, b].map(|v| if a > 0. { byte(v / a) } else { 0 }));
            rgba.push(byte(a));
        }
    }
    if !rgba.chunks_exact(4).any(|p| p[3] > 0) {
        return Err("Move the geometry into the camera view.".into());
    }
    Ok(wipe::Image { size: [img.width as usize, img.height as usize], rgba })
}

pub(super) fn stage(t: &LayerTarget, command: &Command, stop: &dyn Fn() -> bool) -> Result<wipe::Staged, String> {
    describe(t, command)?;
    let Command::Lighting { key, fill, rim, tint, gloss } = *command else {
        return Err(SCOPE.into());
    };
    let c = t.project.comp(t.comp).ok_or(SCOPE)?;
    let before = image(&t.project, t, stop)?;
    let mut project = (*t.project).clone();
    let l = project.comp_mut(t.comp).and_then(|comp| comp.layer_mut(t.layer)).ok_or(STATIC)?;
    let pipe = effectcraft_render::color::Pipe::of(&t.project.settings);
    let [r, g, b] = tint.map(|v| f64::from(if pipe.linear || pipe.linear_blend { ColorSpace::Srgb.decode(v) } else { v }));
    l.props.prop_mut("materialOptions/baseColor").ok_or(STATIC)?.value = Value::Color([r, g, b, 1.]);
    l.props.prop_mut("materialOptions/roughness").ok_or(STATIC)?.value = Value::Scalar(100. - f64::from(gloss));
    let Value::Vec3([x, y, z]) = l.props.prop("transform/position").ok_or(STATIC)?.value else {
        return Err(STATIC.into());
    };
    let span = (l.in_point, l.out_point);
    let d = f64::from(c.width.min(c.height));
    for (name, intensity, pos) in [("Key", key, [x - d, y - d, z - d]), ("Fill", fill, [x + d, y + 0.3 * d, z - d]), ("Rim", rim, [x + 0.75 * d, y - d, z + d])]
    {
        if stop() {
            return Err("Cancelled.".into());
        }
        let mut light = build::layer(&mut project, c, name, LayerSource::Light { kind: LightKind::Point }, (c.width, c.height), None);
        (light.in_point, light.out_point) = span;
        light.props.prop_mut("transform/position").ok_or(STATIC)?.value = Value::Vec3(pos);
        light.props.prop_mut("lightOptions/intensity").ok_or(STATIC)?.value = Value::Scalar(f64::from(intensity));
        project.comp_mut(t.comp).ok_or(SCOPE)?.layers.push(light);
    }
    let after = image(&project, t, stop)?;
    if before.rgba == after.rgba {
        return Err("No visible lighting change at preview size.".into());
    }
    let frames =
        ["Before", "After"].into_iter().map(|label| Frame { seconds: t.time.seconds(), particles: vec![], lines: vec![], detail: label.into() }).collect();
    Ok(wipe::Staged {
        project,
        frames,
        images: vec![before, after],
        summary: "Active camera · CPU thumbnails · 0 before, 1 after. Edit Light Options and Material Options after applying.".into(),
    })
}

#[cfg(test)]
mod tests;
