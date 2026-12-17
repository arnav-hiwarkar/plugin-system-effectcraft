use super::{LayerTarget, Offer, Value, pin};
use effectcraft_geom::{Mat4, vec3};
use effectcraft_project::{ItemKind, Layer, LayerId, LayerSource};
use effectcraft_render::EvalCtx;

/// Part of the approval scope. Never infer a different output from a failed Corner Pin.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Follow {
    pub(super) destination: LayerId,
    base: [f64; 3],
    matrix: Mat4,
}

impl Follow {
    pub(super) fn review(target: &LayerTarget, source: &Layer, dest: &Layer) -> Result<Self, String> {
        let eligible = match dest.source {
            LayerSource::Text | LayerSource::Shape | LayerSource::Null => true,
            LayerSource::Solid { item } => target.project.item(item).is_some_and(|i| matches!(&i.kind, ItemKind::Solid(_))),
            LayerSource::Footage { item } => {
                target.project.item(item).is_some_and(|i| i.proxy.is_none() && matches!(&i.kind, ItemKind::Footage(f) if f.has_video && !f.missing))
            }
            _ => false,
        };
        if !eligible {
            return Err("Choose a solid, available visual footage without a proxy, text, shape or null layer for Position.".into());
        }
        for layer in [source, dest] {
            let mut expression = false;
            layer.props.walk("", &mut |_, p| expression |= p.expr.is_some());
            if expression || !layer.referenced_layers().is_empty() || layer.flow.is_some() {
                return Err("Use independent layers without expressions, layer references or baked Flow.".into());
            }
            if layer.props.groups().filter(|g| g.match_id == "transform").count() != 1 {
                return Err("Expected one Transform group.".into());
            }
            let tr = layer.transform().ok_or("Missing transform.")?;
            if ["positionX", "positionY", "positionZ"].iter().any(|id| tr.get(id).is_some()) {
                return Err("Join Position dimensions.".into());
            }
            for name in ["anchor", "position", "scale", "rotation"] {
                if tr.props().filter(|p| p.match_id == name).count() != 1 {
                    return Err("Expected one property per transform channel.".into());
                }
                let p = tr.get(name).ok_or("Missing transform property.")?;
                let valid = match (&p.value, name) {
                    (Value::Scalar(v), "rotation") => v.is_finite(),
                    (Value::Vec3(v), "anchor" | "scale" | "position") => v.iter().all(|x| x.is_finite()),
                    _ => false,
                };
                if !valid || !p.keys.is_empty() || (name == "position" && (p.static_only || p.hold_only)) {
                    return Err("Use static transforms and an editable Position without existing keys.".into());
                }
            }
        }
        let comp = target.project.comp(target.comp).ok_or("Missing composition.")?;
        let matrix = EvalCtx::new(&target.project, target.comp, comp, target.time).local_matrix(source);
        if matrix.inverse().is_none() {
            return Err("Use a nonzero source scale.".into());
        }
        let Value::Vec3(base) = dest.props.prop("transform/position").ok_or("Missing Position.")?.value else {
            return Err("Expected joined Position.".into());
        };
        Ok(Self { destination: dest.id, base, matrix })
    }

    pub(super) fn positions(self, pins: &[pin::Quad]) -> Result<Vec<[f64; 3]>, String> {
        let center = |q: &pin::Quad| vec3(q.iter().map(|p| p[0]).sum::<f64>() / 4., q.iter().map(|p| p[1]).sum::<f64>() / 4., 0.);
        let start = center(pins.first().ok_or("Missing first frame.")?);
        let [x, y, z] = self.base;
        pins.iter()
            .map(|q| {
                // Only the linear part acts on a displacement. Keep the destination's original pivot and Z.
                let delta = self.matrix.apply_vec(center(q) - start);
                let value = [x + delta.x, y + delta.y, z];
                if !value.iter().all(|v| v.is_finite()) {
                    return Err("Invalid Position. Check the layer transforms.".into());
                }
                Ok(value)
            })
            .collect()
    }
}

impl Offer {
    pub fn writes_position(&self) -> bool {
        self.follow.is_some()
    }

    pub fn preview_positions(&self, pins: &[pin::Quad]) -> Result<Vec<[f64; 3]>, String> {
        self.follow.ok_or("Choose Position before review.")?.positions(pins)
    }
}
