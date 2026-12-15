use super::{LayerTarget, Param, Project, Tick, Uid, write_track};
use craft_plugin_review::recipe::{Field, Formation, Instance, Solid};
use effectcraft_project::{LayerId, LayerSource, PrimitiveKind, Renderer, build};

pub(super) struct Placement {
    pub layers: Vec<LayerId>,
    pub first_position: Uid,
}

pub(super) fn last_frame(target: &LayerTarget) -> Result<Tick, String> {
    let comp = target.project.comp(target.comp).ok_or("The composition is gone.")?;
    let layer = comp.layer(target.layer).ok_or("The selected layer is gone.")?;
    let step = comp.frame_rate.frame_duration().0;
    if step <= 0 || i128::from(layer.out_point.0) - i128::from(layer.in_point.0) < 2 * i128::from(step) {
        return Err("Select a layer at least two frames long for animated solids.".into());
    }
    Ok(Tick(layer.out_point.0 - step))
}

pub(super) fn insert(
    project: &mut Project,
    target: &LayerTarget,
    layout: &Formation,
    field: Option<&Field>,
    preview_pose: Option<usize>,
) -> Result<Placement, String> {
    let comp = project.comp(target.comp).ok_or("The composition is gone.")?.clone();
    if comp.renderer != Renderer::Advanced3D {
        return Err("Choose an Advanced 3D composition for Formation.".into());
    }
    let index = comp.layers.iter().position(|l| l.id == target.layer).ok_or("The selected layer is gone.")?;
    let anchor = comp.layer(target.layer).ok_or("The selected layer is gone.")?;
    let kind = match layout.shape {
        Solid::Cube => PrimitiveKind::Cube,
        Solid::Sphere => PrimitiveKind::Sphere,
        Solid::Cylinder => PrimitiveKind::Cylinder,
        Solid::Cone => PrimitiveKind::Cone,
    };
    let side = f64::from(comp.width.min(comp.height));
    if side == 0.0 {
        return Err("The composition has no dimensions.".into());
    }
    let last = if field.is_some_and(Field::uses_time) { last_frame(target)? } else { anchor.in_point };
    let poses = if let Some(i) = preview_pose {
        if i >= Formation::SAMPLES || !field.is_some_and(Field::uses_time) {
            return Err("Choose a valid pose in an animated Formation.".into());
        }
        layout.at(field, i as f32 / (Formation::SAMPLES - 1) as f32)?
    } else {
        layout.keyframes(field)?
    };
    let count = usize::from(layout.count);
    let samples = poses.len() / count;
    let mut generated = Vec::with_capacity(count);
    let mut ids = Vec::with_capacity(count);
    for index in 0..count {
        let name = format!("Formation {:02} · {}", index + 1, kind.label());
        let mut layer = build::layer(project, &comp, &name, LayerSource::Primitive { kind }, (comp.width, comp.height), None);
        layer.in_point = anchor.in_point;
        layer.out_point = anchor.out_point;
        let start = layer.layer_time(layer.in_point);
        let end = layer.layer_time(last);
        let mut track = |path: &str, value: &dyn Fn(&Instance) -> Param| -> Result<(), String> {
            let prop = layer.props.prop_mut(path).ok_or_else(|| format!("Cannot set the solid property {path}."))?;
            write_track(prop, start, end, samples, |i| value(&poses[i * count + index]));
            Ok(())
        };
        track("transform/position", &|instance| {
            let [x, y, z] = instance.center.map(|v| side * f64::from(v));
            Param::Vec3([f64::from(comp.width) * 0.5 + x, f64::from(comp.height) * 0.5 + y, z])
        })?;
        track("transform/orientation", &|p| Param::Vec3(p.angles.map(f64::from)))?;
        track("materialOptions/baseColor", &|p| {
            let [r, g, b] = p.color.map(f64::from);
            Param::Color([r, g, b, 1.0])
        })?;
        let size = |p: &Instance| Param::Scalar(side * f64::from(p.size));
        match layout.shape {
            Solid::Cube => {
                for path in ["geometryOptions/width", "geometryOptions/height", "geometryOptions/depth"] {
                    track(path, &size)?;
                }
            }
            Solid::Sphere | Solid::Cylinder | Solid::Cone => {
                track("geometryOptions/radius", &|p| Param::Scalar(side * f64::from(p.size) * 0.5))?;
                if layout.shape != Solid::Sphere {
                    track("geometryOptions/height", &size)?;
                }
            }
        }
        let mut fixed = |path: &str, v: f64| -> Result<(), String> {
            let prop = layer.props.prop_mut(path).ok_or_else(|| format!("Cannot set the solid property {path}."))?;
            prop.value = Param::Scalar(v);
            Ok(())
        };
        fixed("materialOptions/metallic", 100.0 * f64::from(layout.metallic))?;
        fixed("materialOptions/roughness", 100.0 * f64::from(layout.roughness))?;
        if layout.shape != Solid::Cube {
            fixed("geometryOptions/segments", 24.0)?;
            if layout.shape == Solid::Sphere {
                fixed("geometryOptions/rings", 12.0)?;
            }
        }
        ids.push(layer.id);
        generated.push(layer);
    }
    let first_position = generated.first().and_then(|l| l.props.prop("transform/position")).ok_or("Missing Formation position.")?.uid;
    let layers = &mut project.comp_mut(target.comp).ok_or("The composition is gone.")?.layers;
    layers.extend(generated);
    layers.rotate_range_right(index.., ids.len());
    Ok(Placement { layers: ids, first_position })
}
