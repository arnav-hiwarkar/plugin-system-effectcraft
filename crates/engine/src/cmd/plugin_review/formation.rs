use super::{Field, LayerTarget, Param, Project, Uid};
use craft_plugin_review::recipe::{Formation, Solid};
use effectcraft_project::{LayerId, LayerSource, PrimitiveKind, Renderer, build};

pub(super) struct Placement {
    pub layers: Vec<LayerId>,
    pub first_position: Uid,
}

pub(super) fn insert(project: &mut Project, target: &LayerTarget, layout: &Formation, field: Option<&Field>) -> Result<Placement, String> {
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
    let instances = layout.instances(field)?;
    let mut generated = Vec::with_capacity(instances.len());
    let mut ids = Vec::with_capacity(instances.len());
    for (index, instance) in instances.iter().enumerate() {
        let name = format!("Formation {:02} · {}", index + 1, kind.label());
        let mut layer = build::layer(project, &comp, &name, LayerSource::Primitive { kind }, (comp.width, comp.height), None);
        layer.in_point = anchor.in_point;
        layer.out_point = anchor.out_point;
        let [x, y, z] = instance.center.map(|v| side * f64::from(v));
        let [r, g, b] = instance.color.map(f64::from);
        let size = side * f64::from(instance.size);
        let mut put = |path: &str, value: Param| -> Result<(), String> {
            let prop = layer.props.prop_mut(path).ok_or_else(|| format!("Cannot set the solid property {path}."))?;
            prop.value = value;
            Ok(())
        };
        put("transform/position", Param::Vec3([f64::from(comp.width) * 0.5 + x, f64::from(comp.height) * 0.5 + y, z]))?;
        put("transform/orientation", Param::Vec3(instance.angles.map(f64::from)))?;
        put("materialOptions/baseColor", Param::Color([r, g, b, 1.0]))?;
        put("materialOptions/metallic", Param::Scalar(100.0 * f64::from(layout.metallic)))?;
        put("materialOptions/roughness", Param::Scalar(100.0 * f64::from(layout.roughness)))?;
        match layout.shape {
            Solid::Cube => {
                for path in ["geometryOptions/width", "geometryOptions/height", "geometryOptions/depth"] {
                    put(path, Param::Scalar(size))?;
                }
            }
            Solid::Sphere | Solid::Cylinder | Solid::Cone => {
                put("geometryOptions/radius", Param::Scalar(size * 0.5))?;
                if layout.shape != Solid::Sphere {
                    put("geometryOptions/height", Param::Scalar(size))?;
                }
                put("geometryOptions/segments", Param::Scalar(24.0))?;
                if layout.shape == Solid::Sphere {
                    put("geometryOptions/rings", Param::Scalar(12.0))?;
                }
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
