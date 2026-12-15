use super::{FrameSpan, LayerTarget, Param, Project, Uid, settled};
use craft_plugin_review::recipe::{Field, LayerPlane, Motion, Simulation};
use effectcraft_keyframe::{Keyframe, set_key};
use effectcraft_project::build::{self, Ids};
use effectcraft_project::{Comp, Layer, LayerId, LayerSource, Property};
use effectcraft_time::Tick;

/// Keys one Motion may write: two tracks on every layer, character or word, changing at every
/// sample.
pub const MOTION_KEYS: usize = Motion::LIMIT * 2 * Motion::SAMPLES;

/// What one Motion animates. The user chooses it before Enable and the grant is bound to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MotionUnits {
    /// Position and Opacity of each selected layer, staggered in selection order.
    #[default]
    Layers,
    /// One native text animator per character of one text layer (spaces skipped).
    Characters,
    /// One native text animator per word of one text layer.
    Words,
}

impl MotionUnits {
    pub const ALL: [Self; 3] = [Self::Layers, Self::Characters, Self::Words];

    pub fn label(self) -> &'static str {
        match self {
            Self::Layers => "Whole layers",
            Self::Characters => "Each character",
            Self::Words => "Each word",
        }
    }

    fn noun(self) -> &'static str {
        match self {
            Self::Layers => "layers",
            Self::Characters => "characters",
            Self::Words => "words",
        }
    }

    /// The Range Selector's Based On: Characters Excluding Spaces or Words.
    fn based_on(self) -> Option<u32> {
        match self {
            Self::Layers => None,
            Self::Characters => Some(1),
            Self::Words => Some(2),
        }
    }
}

/// Which of the 33 samples become keys. Every choice keeps the first and the last sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeySpacing {
    #[default]
    EverySample,
    EverySecond,
    EveryFourth,
    EveryEighth,
    Ends,
}

impl KeySpacing {
    pub const ALL: [Self; 5] = [Self::EverySample, Self::EverySecond, Self::EveryFourth, Self::EveryEighth, Self::Ends];

    fn stride(self) -> usize {
        match self {
            Self::EverySample => 1,
            Self::EverySecond => 2,
            Self::EveryFourth => 4,
            Self::EveryEighth => 8,
            Self::Ends => Motion::SAMPLES - 1,
        }
    }

    /// Keys per changing track.
    pub fn count(self) -> usize {
        (Motion::SAMPLES - 1) / self.stride() + 1
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::EverySample => "33 keys, every sample",
            Self::EverySecond => "17 keys, every second sample",
            Self::EveryFourth => "9 keys, every fourth sample",
            Self::EveryEighth => "5 keys, every eighth sample",
            Self::Ends => "2 keys, first and last sample",
        }
    }
}

/// How the written keys interpolate in time. The spatial path between Position keys stays
/// straight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyEase {
    #[default]
    Linear,
    /// Easy Ease at the first and last key, automatic Bezier between them.
    Smooth,
    /// Each key holds until the next.
    Hold,
}

impl KeyEase {
    pub const ALL: [Self; 3] = [Self::Linear, Self::Smooth, Self::Hold];

    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Smooth => "Smooth",
            Self::Hold => "Hold",
        }
    }
}

/// The native keys Apply writes for a Motion. Changing them after Enable needs no new review:
/// the same tracks are written to the same granted properties.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MotionKeys {
    pub spacing: KeySpacing,
    pub ease: KeyEase,
}

pub(super) struct Keyed {
    /// The keyed Position property, or the added animator, of each granted layer or unit.
    pub props: Vec<(LayerId, Uid)>,
}

/// Why `layer` cannot take a Motion of `units`, if it cannot.
pub(super) fn refusal(layer: &Layer, motion: &Motion, units: MotionUnits) -> Option<String> {
    let name = &layer.name;
    if layer.switches.locked || !layer.switches.video {
        return Some(format!("{name} is locked or hidden."));
    }
    if motion.text_only && !matches!(layer.source, LayerSource::Text) {
        return Some(format!("This motion animates text layers only. Deselect {name}."));
    }
    if matches!(layer.source, LayerSource::Camera | LayerSource::Light { .. }) {
        return Some(format!("{name} has no pixels to move."));
    }
    match units {
        MotionUnits::Layers => layer_refusal(layer),
        MotionUnits::Characters | MotionUnits::Words => text_refusal(layer, motion, units).err(),
    }
}

/// Whole-layer Motion adds composition-pixel offsets to Position and multiplies Opacity, so it
/// only writes where nothing else animates them.
fn layer_refusal(layer: &Layer) -> Option<String> {
    let name = &layer.name;
    if layer.switches.three_d {
        return Some(format!("{name} is a 3D layer. Whole-layer Motion needs 2D Position in composition pixels."));
    }
    if layer.parent.is_some() {
        return Some(format!("{name} has a parent. Motion offsets are in composition pixels; unparent it first."));
    }
    let Some(transform) = layer.transform() else { return Some(format!("{name} has no transform.")) };
    if transform.get("positionX").is_some() {
        return Some(format!("{name} uses separate Position dimensions."));
    }
    for (id, label) in [("position", "Position"), ("opacity", "Opacity")] {
        let Some(prop) = transform.get(id) else { return Some(format!("{name} has no {label}.")) };
        if !prop.keys.is_empty() {
            return Some(format!("{name} already has {label} keys. Motion never replaces keys."));
        }
        if prop.expr.is_some() {
            return Some(format!("{name} has a {label} expression."));
        }
    }
    None
}

/// The characters or words of a text layer a per-unit Motion animates, counted as the text
/// layout counts them: whitespace splits words, and characters skip it.
fn text_refusal(layer: &Layer, motion: &Motion, units: MotionUnits) -> Result<usize, String> {
    let name = &layer.name;
    if !motion.text_only {
        return Err("Only a text-only Motion package can animate characters or words.".into());
    }
    if !matches!(layer.source, LayerSource::Text) {
        return Err(format!("{name} is not a text layer."));
    }
    let source = layer.props.prop("text/sourceText").ok_or_else(|| format!("{name} has no Source Text."))?;
    if !source.keys.is_empty() || source.expr.is_some() {
        return Err(format!("{name}'s Source Text has keys or an expression, so its {} change over time.", units.noun()));
    }
    let Param::Text(doc) = &source.value else { return Err(format!("{name} has no Source Text.")) };
    let animators = layer.props.group("text/animators").ok_or_else(|| format!("{name} has no text animator list."))?;
    if animators.groups().next().is_some() {
        return Err(format!("{name} already has text animators. Motion never changes them; remove them or animate whole layers."));
    }
    let count = match units {
        MotionUnits::Words => doc.text.split_whitespace().count(),
        _ => doc.text.chars().filter(|c| !c.is_whitespace()).count(),
    };
    if count == 0 {
        return Err(format!("{name} has no {} to animate.", units.noun()));
    }
    if count > Motion::LIMIT {
        return Err(format!("{name} has {count} {}; one Motion animates at most {}. Shorten the text or animate words.", units.noun(), Motion::LIMIT));
    }
    Ok(count)
}

/// The layers a Motion would key, in selection order: 1 to [`Motion::LIMIT`] of them, each
/// accepted by [`refusal`]. Characters and words come from exactly one text layer.
pub(super) fn admit(comp: &Comp, selection: &[LayerId], motion: &Motion, units: MotionUnits) -> Result<(), String> {
    if selection.is_empty() {
        return Err("Select the layers to animate, in the order they should start.".into());
    }
    if units != MotionUnits::Layers && selection.len() != 1 {
        return Err(format!("Select one text layer to animate its {}.", units.noun()));
    }
    if selection.len() > Motion::LIMIT {
        return Err(format!("Select at most {} layers for Motion ({} selected).", Motion::LIMIT, selection.len()));
    }
    for id in selection {
        let layer = comp.layer(*id).ok_or("A selected layer is gone.")?;
        if let Some(refusal) = refusal(layer, motion, units) {
            return Err(refusal);
        }
    }
    Ok(())
}

/// How many tracks a Motion of `units` on the selection needs.
pub(super) fn track_count(comp: &Comp, selection: &[LayerId], motion: &Motion, units: MotionUnits) -> Result<usize, String> {
    admit(comp, selection, motion, units)?;
    match (units, selection) {
        (MotionUnits::Layers, _) => Ok(selection.len()),
        (_, [id]) => text_refusal(comp.layer(*id).ok_or("A selected layer is gone.")?, motion, units),
        _ => Err(format!("Select one text layer to animate its {}.", units.noun())),
    }
}

/// The kit's samples for `count` layers or units, checked before any of them touches a layer.
fn tracks(
    motion: &Motion,
    field: Option<&Field>,
    count: usize,
    contacts: Option<(Simulation, LayerPlane<'_>)>,
    stopped: &dyn Fn() -> bool,
) -> Result<Vec<Vec<[f32; 3]>>, String> {
    let tracks = match contacts {
        Some((simulation, plane)) => motion.simulated_tracks(&simulation, plane, field, stopped)?,
        None => motion.tracks(field, count)?,
    };
    let whole = tracks.len() == count && tracks.iter().all(|t| t.len() == Motion::SAMPLES);
    let sane = tracks.iter().flatten().all(|[x, y, o]| x.is_finite() && y.is_finite() && (0.0..=1.0).contains(o));
    if !whole || !sane {
        return Err("The motion samples are incomplete or out of range.".into());
    }
    Ok(tracks)
}

/// Write the samples `keys` keeps from `start` to `end`, or only the first value when every
/// sample settles on it. Returns the number of keys written.
fn write_keys(prop: &mut Property, start: Tick, end: Tick, keys: MotionKeys, sample: impl Fn(usize) -> Param) -> usize {
    prop.value = sample(0);
    if (1..Motion::SAMPLES).all(|i| settled(&sample(i), &prop.value)) {
        return 0;
    }
    let last = Motion::SAMPLES - 1;
    let span = i128::from(end.0) - i128::from(start.0);
    let count = keys.spacing.count();
    prop.keys.reserve_exact(count);
    for (n, i) in (0..=last).step_by(keys.spacing.stride()).enumerate() {
        let time = Tick((i128::from(start.0) + span * i as i128 / last as i128) as i64);
        let mut key = Keyframe::new(time, sample(i));
        match keys.ease {
            KeyEase::Linear => {}
            KeyEase::Smooth => {
                key = key.eased();
                key.auto_bezier = n > 0 && n + 1 < count;
            }
            KeyEase::Hold => key = key.hold(),
        }
        key.spatial_auto = false;
        set_key(&mut prop.keys, key);
    }
    count
}

/// Add the reviewed Motion to the target: whole layers or one text layer's characters or
/// words, as granted. The samples span the first selected layer's visible frames; each layer
/// keeps its own layer time. With `pose`, everything instead holds that one sample unkeyed, for
/// preview only.
pub(super) fn insert(
    project: &mut Project,
    target: &LayerTarget,
    (motion, units): (&Motion, MotionUnits),
    (field, simulation): (Option<&Field>, Option<Simulation>),
    keys: MotionKeys,
    pose: Option<usize>,
    stopped: &dyn Fn() -> bool,
) -> Result<Keyed, String> {
    if pose.is_some_and(|i| i >= Motion::SAMPLES) {
        return Err("Choose a pose inside the motion.".into());
    }
    let comp = project.comp(target.comp).ok_or("The composition is gone.")?;
    let count = track_count(comp, &target.layers, motion, units)?;
    let size = [f64::from(comp.width), f64::from(comp.height)];
    if size[0].min(size[1]) <= 0.0 {
        return Err("The composition has no dimensions.".into());
    }
    let bounds = FrameSpan::motion_bounds(target)?;
    // Pivot values are read only in the granted job or the matching transaction.
    // No project handles, pixels or identifiers go to the package expression.
    let mut positions = Vec::new();
    let contacts = if let Some(sim) = simulation {
        if units != MotionUnits::Layers {
            return Err("Disc contacts require whole layers.".into());
        }
        positions.reserve_exact(count);
        for &id in target.layers.iter() {
            let position = comp.layer(id).and_then(|l| l.transform()).and_then(|t| t.get("position")).ok_or("Missing Position.")?;
            let Param::Vec3(p) = position.value else { return Err("Expected a 2D layer pivot.".into()) };
            positions.push([p[0] as f32, p[1] as f32]);
        }
        Some((sim, LayerPlane { size: size.map(|v| v as f32), positions: &positions }))
    } else {
        None
    };
    let tracks = tracks(motion, field, count, contacts, stopped)?;
    let track = Track { size, bounds, keys, pose, stopped };
    match units {
        MotionUnits::Layers => track.layers(project, target, &tracks),
        MotionUnits::Characters | MotionUnits::Words => track.units(project, target, units, &tracks),
    }
}

/// Where and how the checked samples are written.
struct Track<'a> {
    size: [f64; 2],
    bounds: (Tick, Tick),
    keys: MotionKeys,
    pose: Option<usize>,
    stopped: &'a dyn Fn() -> bool,
}

impl Track<'_> {
    /// Hold `prop` at the pose, or key it. Returns the keys written.
    fn write(&self, prop: &mut Property, (start, end): (Tick, Tick), sample: impl Fn(usize) -> Param) -> usize {
        match self.pose {
            Some(i) => {
                prop.value = sample(i);
                0
            }
            None => write_keys(prop, start, end, self.keys, sample),
        }
    }

    /// Position plus the sample's offset (fractions of the composition, already scaled by
    /// travel) and Opacity times its multiplier on every selected layer.
    fn layers(&self, project: &mut Project, target: &LayerTarget, tracks: &[Vec<[f32; 3]>]) -> Result<Keyed, String> {
        let (first, last) = self.bounds;
        let size = self.size;
        let mut written = 0;
        let mut keyed = Vec::with_capacity(target.layers.len());
        for (&id, samples) in target.layers.iter().zip(tracks) {
            if (self.stopped)() {
                return Err("Preview cancelled.".into());
            }
            let layer = super::super::layer_mut(project, target.comp, id).map_err(|e| e.to_string())?;
            let span = (layer.layer_time(first), layer.layer_time(last));
            let transform = layer.props.sub_mut("transform").ok_or("A selected layer has no transform.")?;
            let position = transform.prop_mut("position").ok_or("A selected layer has no Position.")?;
            let Param::Vec3(base) = position.value else { return Err("A selected layer's Position is not a point.".into()) };
            let uid = position.uid;
            written += self.write(position, span, |i| {
                let [x, y, _] = samples[i];
                Param::Vec3([base[0] + f64::from(x) * size[0], base[1] + f64::from(y) * size[1], base[2]])
            });
            let opacity = transform.prop_mut("opacity").ok_or("A selected layer has no Opacity.")?;
            let Param::Scalar(base) = opacity.value else { return Err("A selected layer's Opacity is not a number.".into()) };
            written += self.write(opacity, span, |i| Param::Scalar(base * f64::from(samples[i][2])));
            if written > MOTION_KEYS {
                return Err(format!("This motion would write more than {MOTION_KEYS} keys."));
            }
            keyed.push((id, uid));
        }
        Ok(Keyed { props: keyed })
    }

    /// One native text animator per character or word, added after the layer's (empty) list:
    /// an Index Range Selector picks exactly that unit, and its Position and Opacity carry the
    /// unit's track. Offsets are fractions of the composition in the text layer's own pixels;
    /// Opacity is the sample's multiplier of 100%.
    fn units(&self, project: &mut Project, target: &LayerTarget, units: MotionUnits, tracks: &[Vec<[f32; 3]>]) -> Result<Keyed, String> {
        let &[id] = &target.layers[..] else { return Err(format!("Select one text layer to animate its {}.", units.noun())) };
        let based_on = units.based_on().ok_or("Choose characters or words.")?;
        let (first, last) = self.bounds;
        let size = self.size;
        let mut next = project.next_id;
        let layer = super::super::layer_mut(project, target.comp, id).map_err(|e| e.to_string())?;
        let span = (layer.layer_time(first), layer.layer_time(last));
        let three_d = super::super::text_anim::per_char_on(layer);
        let mut ids = Ids(&mut next);
        let mut written = 0;
        let mut added = Vec::with_capacity(tracks.len());
        for (index, samples) in tracks.iter().enumerate() {
            if (self.stopped)() {
                return Err("Preview cancelled.".into());
            }
            let label = if units == MotionUnits::Words { "Word" } else { "Character" };
            let mut animator = build::text_animator(&mut ids, &format!("Motion {label} {}", index + 1), Vec::new());
            for (path, value) in [
                ("selectors/rangeSelector/advanced/units", Param::Enum(1)),
                ("selectors/rangeSelector/advanced/basedOn", Param::Enum(based_on)),
                ("selectors/rangeSelector/start", Param::Scalar(index as f64)),
                ("selectors/rangeSelector/end", Param::Scalar(index as f64 + 1.0)),
            ] {
                animator.prop_mut(path).ok_or("The text animator has no Range Selector.")?.value = value;
            }
            let props = animator.sub_mut("properties").ok_or("The text animator has no Properties.")?;
            for kind in ["position", "opacity"] {
                props.children.extend(build::text_anim_props(&mut ids, kind, three_d).into_iter().map(Into::into));
            }
            let position = props.get_mut("position").ok_or("The text animator has no Position.")?;
            written += self.write(position, span, |i| {
                let [x, y, _] = samples[i];
                Param::Vec3([f64::from(x) * size[0], f64::from(y) * size[1], 0.0])
            });
            let opacity = props.get_mut("opacity").ok_or("The text animator has no Opacity.")?;
            written += self.write(opacity, span, |i| Param::Scalar(100.0 * f64::from(samples[i][2])));
            if written > MOTION_KEYS {
                return Err(format!("This motion would write more than {MOTION_KEYS} keys."));
            }
            added.push(animator);
        }
        let animators = layer.props.group_mut("text/animators").ok_or("The text layer has no Animators group.")?;
        let mut keyed = Vec::with_capacity(added.len());
        for animator in added {
            keyed.push((id, animator.uid));
            animators.children.push(animator.into());
        }
        project.next_id = next;
        Ok(Keyed { props: keyed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use effectcraft_keyframe::TextDoc;
    use effectcraft_project::build::Ids;
    use effectcraft_time::FrameRate;

    fn text_layer(text: &str) -> Layer {
        let mut project = Project::default();
        let comp = Comp::new(64, 64, FrameRate::FPS_30, Tick::from_seconds_f64(1.0));
        let mut layer = build::layer(&mut project, &comp, "Title", LayerSource::Text, (64, 64), None);
        if let Some(source) = layer.props.prop_mut("text/sourceText") {
            source.value = Param::Text(Box::new(TextDoc::plain(text)));
        }
        layer
    }

    #[test]
    fn sparser_keys_still_start_and_end_on_the_samples() {
        let mut next = 1;
        let (start, end) = (Tick(0), Tick::from_seconds_f64(1.0));
        let sample = |i: usize| Param::Scalar(i as f64);
        let mut written = Vec::new();
        for spacing in KeySpacing::ALL {
            let mut prop = Ids(&mut next).prop("opacity", "Opacity", Param::Scalar(100.0));
            let count = write_keys(&mut prop, start, end, MotionKeys { spacing, ease: KeyEase::Smooth }, sample);
            assert_eq!(count, prop.keys.len(), "the count is what was written");
            let (first, last) = (&prop.keys[0], &prop.keys[prop.keys.len() - 1]);
            assert!(first.time == start && last.time == end, "keys span the whole motion");
            assert!(first.value == sample(0) && last.value == sample(Motion::SAMPLES - 1), "ends keep the first and last sample");
            written.push(count);
        }
        assert!(written.windows(2).all(|w| w[0] > w[1]), "each spacing writes fewer keys than the one before");
        let mut still = Ids(&mut next).prop("opacity", "Opacity", Param::Scalar(100.0));
        assert_eq!(write_keys(&mut still, start, end, MotionKeys::default(), |_| Param::Scalar(40.0)), 0, "a still track stays a value");
    }

    #[test]
    fn text_units_are_counted_like_the_layout_and_bounded() {
        let text = Motion { text_only: true, ..Motion::default() };
        let layer = text_layer("  Hi  there ");
        assert_eq!(text_refusal(&layer, &text, MotionUnits::Words), Ok(2));
        assert_eq!(text_refusal(&layer, &text, MotionUnits::Characters), Ok(7));
        assert!(text_refusal(&layer, &Motion::default(), MotionUnits::Words).is_err(), "only text-only packages animate units");
        assert!(text_refusal(&text_layer("Thirteen chars"), &text, MotionUnits::Characters).is_err(), "more units than tracks");
        assert!(text_refusal(&text_layer("   "), &text, MotionUnits::Words).is_err(), "nothing to animate");
        let mut animated = text_layer("Hi");
        let mut next = 1_000;
        let animator = build::text_animator(&mut Ids(&mut next), "Existing", Vec::new());
        if let Some(list) = animated.props.group_mut("text/animators") {
            list.children.push(animator.into());
        }
        assert!(text_refusal(&animated, &text, MotionUnits::Characters).is_err(), "existing animators are never changed");
        assert!(refusal(&animated, &text, MotionUnits::Layers).is_none(), "whole-layer motion ignores text animators");
    }
}
