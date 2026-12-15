use super::{LayerLook, LayerTarget, Settings, Tick};
use effectcraft_geom::{Mat3, vec2};
use effectcraft_project::Project;
use effectcraft_raster::Image;
use effectcraft_render::{EvalCtx, ExprHost};

/// One private preview frame, with what the dialog needs to place layer points on it.
pub struct LayerFrame {
    pub image: Image,
    pub gpu_report: Option<String>,
    pub report: Vec<String>,
    /// The composition size the image covers, in composition pixels.
    pub comp: [f64; 2],
    /// The frame this image shows, as an index into [`FrameSpan`].
    pub frame: Option<u32>,
    /// Where Beacon's layer positions land on this frame. None for other operations and for the
    /// original frame.
    pub light: Option<LightView>,
}

/// Beacon's light space (fractions of the layer's effect bounds) on one rendered frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightView {
    to_comp: Mat3,
    size: [f64; 2],
}

impl LightView {
    /// The composition pixel of a position given as fractions of the layer.
    pub fn to_comp(&self, fraction: [f64; 2]) -> Option<[f64; 2]> {
        let v = self.to_comp.apply(vec2(fraction[0] * self.size[0], fraction[1] * self.size[1]));
        (v.x.is_finite() && v.y.is_finite()).then_some([v.x, v.y])
    }

    /// The layer position under a composition pixel, clamped to the layer. None when the pixel
    /// does not map back onto the layer plane.
    pub fn to_fraction(&self, comp: [f64; 2]) -> Option<[f64; 2]> {
        if !self.size.iter().all(|s| s.is_finite() && *s > 0.0) {
            return None;
        }
        let v = self.to_comp.inverse()?.apply(vec2(comp[0], comp[1]));
        let f = [v.x / self.size[0], v.y / self.size[1]];
        f.iter().all(|c| c.is_finite()).then(|| f.map(|c| c.clamp(0.0, 1.0)))
    }
}

/// The frames a dialog can inspect: every composition frame from the layer's first visible frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameSpan {
    /// Composition frame number of index 0.
    pub first: i64,
    /// Number of frames; at least one.
    pub count: u32,
    /// Index of the frame the grant was made at, when it lies on the frame grid.
    pub enabled_at: Option<u32>,
}

impl FrameSpan {
    pub(super) fn of(target: &LayerTarget) -> Result<Self, String> {
        let comp = target.project.comp(target.comp).ok_or("The composition is gone.")?;
        let layer = comp.layer(target.layer).ok_or("The selected layer is gone.")?;
        let rate = comp.frame_rate;
        if rate.num <= 0 || rate.den <= 0 || layer.out_point <= layer.in_point {
            return Err("The layer has no visible frames.".into());
        }
        let on_or_after = |t: Tick| {
            let index = rate.frame_at(t);
            if rate.tick_of(index) < t { index.saturating_add(1) } else { index }
        };
        // A sequence can move items beyond the old anchor's visible span.
        let (first, end) = if target.timeline { (0, on_or_after(comp.duration)) } else { (on_or_after(layer.in_point), on_or_after(layer.out_point)) };
        if first >= end {
            return Err("No composition frame starts inside this layer.".into());
        }
        let count = u32::try_from(end.saturating_sub(first)).unwrap_or(u32::MAX);
        let grant = rate.frame_at(target.time);
        let enabled_at = (rate.tick_of(grant) == target.time)
            .then(|| grant.checked_sub(first))
            .flatten()
            .and_then(|offset| u32::try_from(offset).ok())
            .filter(|&i| i < count);
        Ok(Self { first, count, enabled_at })
    }

    pub(super) fn motion_bounds(target: &LayerTarget) -> Result<(Tick, Tick), String> {
        let span = Self::of(target)?;
        if span.count < 2 {
            return Err("Choose a layer containing at least two composition frames for motion.".into());
        }
        let rate = target.project.comp(target.comp).ok_or("The composition is gone.")?.frame_rate;
        let last = span.first.checked_add(i64::from(span.count - 1)).ok_or("Frame range overflow.")?;
        Ok((rate.tick_of(span.first), rate.tick_of(last)))
    }

    /// The composition time a dialog renders for `look`: the granted frame, or one inspected frame.
    pub(super) fn time(target: &LayerTarget, look: &LayerLook) -> Result<Tick, String> {
        let Some(i) = look.preview_frame else { return Ok(target.time) };
        if look.preview_pose.is_some() {
            return Err("Inspect a pose or a frame, not both.".into());
        }
        let span = Self::of(target)?;
        if i >= span.count {
            return Err("Choose a frame inside the preview span.".into());
        }
        let rate = target.project.comp(target.comp).ok_or("The composition is gone.")?.frame_rate;
        Ok(rate.tick_of(span.first.saturating_add(i64::from(i))))
    }
}

/// Beacon's light space on the private copy after the effect was added, at `time`.
pub(super) fn light(project: &Project, target: &LayerTarget, look: &LayerLook, time: Tick, expr: Option<&dyn ExprHost>) -> Option<LightView> {
    if !matches!(look.settings, Settings::Beacon { .. }) {
        return None;
    }
    let comp = project.comp(target.comp)?;
    let layer = comp.layer(target.layer)?;
    let mut ctx = EvalCtx::new(project, target.comp, comp, time);
    ctx.expr = expr;
    Some(LightView { to_comp: ctx.effect_to_comp(layer), size: effectcraft_render::effect_bounds(project, comp, layer).0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_positions_round_trip_through_a_moved_layer() {
        let view = LightView { to_comp: Mat3::layer_2d(vec2(100.0, 50.0), vec2(320.0, 180.0), vec2(200.0, 200.0), 90.0), size: [200.0, 100.0] };
        let at = view.to_comp([0.25, 0.75]).unwrap();
        let back = view.to_fraction(at).unwrap();
        assert!((back[0] - 0.25).abs() < 1e-9 && (back[1] - 0.75).abs() < 1e-9, "{back:?}");
        let outside = view.to_fraction([-1.0e6, -1.0e6]).unwrap();
        assert!(outside.iter().all(|c| (0.0..=1.0).contains(c)), "clamped to the layer");
        let flat = LightView { to_comp: Mat3([[0.0; 3]; 3]), size: [200.0, 100.0] };
        assert_eq!(flat.to_fraction([10.0, 10.0]), None, "a degenerate plane maps no point");
    }
}
