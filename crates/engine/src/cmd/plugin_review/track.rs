use super::{LayerTarget, PreviewTask};
use crate::Session;
use craft_plugin_review::{
    field::{perspective as pin, tracking::Plane},
    library::Host,
    tool::{Command, Ticket, ToolGrant, ToolOffer},
};
use effectcraft_project::{AutoOrient, FootageKind, ItemId, ItemKind, Keyframe, LayerSource, Value, build::Ids};
use effectcraft_render::{CancellableFootage, FootageSource};
use effectcraft_time::Tick;

#[derive(Clone, Copy, PartialEq)]
pub struct Region {
    pub origin: [u32; 2],
    pub size: [u32; 2],
    pub count: usize,
}

#[derive(Clone)]
pub struct Offer {
    tool: ToolOffer,
    target: LayerTarget,
    item: ItemId,
    radius: u8,
    stabilize: bool,
    follow: Option<Follow>,
    size: [u32; 2],
    times: Vec<(Tick, Tick)>,
    pub description: String,
}

#[derive(Clone, PartialEq)]
struct Scope {
    follow: Option<Follow>,
    target: LayerTarget,
    region: Region,
}

pub struct Run {
    offer: Offer,
    region: Region,
    grant: ToolGrant<Scope>,
    ticket: Ticket,
    crops: Vec<Vec<u8>>,
    anchors: Vec<Option<pin::Centers>>,
    state: State,
}

enum State {
    First,
    Anchor(String),
    Following(Box<pin::Session>),
    Review { solve: pin::Solve, keys: Vec<pin::Key>, plan: pin::Plan },
}

impl Offer {
    pub fn stabilizes(&self) -> bool {
        self.stabilize
    }
    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    pub fn limit(&self) -> usize {
        self.times.len()
    }

    pub fn range(&self, region: Region) -> Result<String, String> {
        if !(2..=self.limit()).contains(&region.count)
            || (0..2).any(|i| {
                !(32..=1024).contains(&region.size[i]) || region.origin[i] > self.size[i].saturating_sub(region.size[i]) || region.size[i] > self.size[i]
            })
            || region.size[0] as usize * region.size[1] as usize * region.count > 32 * 1024 * 1024
        {
            return Err("Choose 2–120 available frames and a 32–1024 px crop within the source, up to 32 MiB total.".into());
        }
        Ok(format!(
            "Source {:.4}–{:.4} s · {} frames · search ±{} px",
            self.times[0].0.seconds(),
            self.times[region.count - 1].0.seconds(),
            region.count,
            self.radius
        ))
    }
}

impl Session {
    pub fn tracking_package(&self) -> bool {
        self.plugin_review.tool_offer(Host::EffectCraft).is_ok_and(|o| matches!(o.tool.command, Command::Track { .. }))
    }

    pub fn tracking_offer(&self) -> Result<Offer, String> {
        self.track_output(false)
    }

    pub fn position_tracking_offer(&self) -> Result<Offer, String> {
        self.track_output(true)
    }

    fn track_output(&self, position: bool) -> Result<Offer, String> {
        let tool = self.plugin_review.tool_offer(Host::EffectCraft)?;
        let Command::Track { radius, stabilize } = tool.tool.command else { return Err("Choose a tracking tool.".into()) };
        if position && stabilize {
            return Err("Position requires a non-stabilizing Track package.".into());
        }
        let target = self.scene_target()?;
        let comp = target.project.comp(target.comp).ok_or("Missing composition.")?;
        let destination = match (&*target.layers, stabilize) {
            ([source], true) => *source,
            ([source, overlay], false) if source != overlay => *overlay,
            _ if position => return Err("Select the video first, then one different layer for Position.".into()),
            _ => return Err(if stabilize { "Select one video layer to stabilize." } else { "Select a video layer then a matching overlay layer." }.into()),
        };
        let source = comp.layer(target.layer).ok_or("Missing source.")?;
        let dest = comp.layer(destination).ok_or("Missing destination.")?;
        let LayerSource::Footage { item } = source.source else { return Err("Select video footage first.".into()) };
        let input = target.project.item(item).ok_or("Missing footage.")?;
        let ItemKind::Footage(f) = &input.kind else { return Err("Missing video.".into()) };
        let size = [f.width, f.height];
        if !f.has_video
            || f.missing
            || f.kind != FootageKind::Video
            || input.proxy.is_some()
            || f.pixel_aspect != 1.
            || comp.pixel_aspect != 1.
            || f.frame_rate != comp.frame_rate
            || f.native_rate.is_some_and(|rate| rate != f.frame_rate)
            || size.iter().any(|d| !(32..=16384).contains(d))
            || u64::from(f.width) * u64::from(f.height) > 33_554_432
        {
            return Err("Use square-pixel video at composition rate without a proxy or rate conform, up to 32 megapixels.".into());
        }
        if !stabilize && !position {
            let aligned = match dest.source {
                LayerSource::Footage { item } => target.project.item(item).is_some_and(|i| {
                    i.proxy.is_none()
                        && matches!(&i.kind, ItemKind::Footage(o) if o.has_video && !o.missing && o.pixel_aspect == 1. && [o.width,o.height]==size)
                }),
                LayerSource::Solid { item } => {
                    matches!(target.project.item(item).map(|i| &i.kind), Some(ItemKind::Solid(o)) if o.pixel_aspect == 1. && [o.width,o.height]==size)
                }
                _ => false,
            };
            if !aligned {
                return Err("Use a solid or footage overlay matching the video dimensions and pixel aspect.".into());
            }
        }
        if dest.switches.locked && position {
            return Err("Unlock the Position destination.".into());
        }
        if dest.switches.locked || (!position && !dest.switches.effects) {
            return Err("Unlock the destination and enable effects.".into());
        }
        for layer in [source, dest] {
            if comp.layers.iter().filter(|l| l.id == layer.id).count() != 1
                || layer.parent.is_some()
                || layer.switches.three_d
                || layer.switches.adjustment
                || !matches!(layer.auto_orient, AutoOrient::Off)
                || layer.stretch != 100.
                || layer.props.get("timeRemap").is_some()
                || layer.effects().is_none_or(|g| g.groups().next().is_some())
            {
                return Err("Use independent 2D layers at normal speed without effects, auto-orientation or time remapping.".into());
            }
            if !stabilize && !position {
                let tr = layer.transform().ok_or("Missing transform.")?;
                if tr.get("positionX").is_some() {
                    return Err("Join Position dimensions.".into());
                }
                for name in ["anchor", "position", "scale", "rotation"] {
                    let p = tr.get(name).ok_or("Missing transform property.")?;
                    if !p.keys.is_empty() || p.expr.is_some() || source.transform().and_then(|t| t.get(name)).is_none_or(|q| q.value != p.value) {
                        return Err("Match static Anchor, Position, Scale and Rotation on both layers.".into());
                    }
                }
            }
        }
        let follow = if position { Some(Follow::review(&target, source, dest)?) } else { None };
        let rate = comp.frame_rate;
        let first = rate.frame_at(target.time);
        if target.time < Tick::ZERO || rate.tick_of(first) != target.time {
            return Err("Start on a composition frame.".into());
        }
        let mut times = Vec::new();
        for n in 0..120 {
            let at = rate.tick_of(first.saturating_add(n));
            let t = source.layer_time(at);
            if at >= comp.duration.min(comp.work_area.1)
                || !source.is_active_at(at)
                || !dest.is_active_at(at)
                || t < Tick::ZERO
                || t >= f.duration
                || rate.tick_of(rate.frame_at(t)) != t
                || times.last().is_some_and(|&(prev, _)| rate.frame_at(prev).checked_add(1) != Some(rate.frame_at(t)))
            {
                break;
            }
            times.push((t, dest.layer_time(at)));
        }
        if times.len() < 2 {
            return Err("Choose two or more adjacent frames inside both layers before the work area ends. Align video start to a frame.".into());
        }
        let mode = if position {
            "Keep initial offset · write Position"
        } else if stabilize {
            "Stabilize video · write Corner Pin"
        } else {
            "Pin whole overlay to features · write Corner Pin"
        };
        let description = format!(
            "Read {} #{} · footage #{} · {} × {}\n{} on {} #{} from {:.4} s",
            source.name,
            source.id.0,
            item.0,
            f.width,
            f.height,
            mode,
            dest.name,
            dest.id.0,
            target.time.seconds()
        );
        Ok(Offer { tool, target, item, radius, stabilize, follow, size, times, description })
    }

    pub fn check_tracking(&self, offer: &Offer) -> Result<(), String> {
        if self.command_gate.is_some() || self.scene_target()? != offer.target || !offer.tool.is_current(&self.plugin_review) {
            return Err("Project, footage, selection, time or package changed. Review again on the desktop.".into());
        }
        Ok(())
    }

    pub fn enable_tracking(&self, offer: Offer, region: Region) -> Result<Run, String> {
        self.check_tracking(&offer)?;
        offer.range(region)?;
        let scope = Scope { follow: offer.follow, target: offer.target.clone(), region };
        let grant = self.plugin_review.enable_tool(&offer.tool, scope.clone())?;
        let ticket = grant.begin(&self.plugin_review, &scope)?;
        Ok(Run { offer, region, grant, ticket, crops: vec![], anchors: vec![], state: State::First })
    }

    pub fn check_tracking_run(&self, run: &Run) -> Result<(), String> {
        self.check_tracking(&run.offer)?;
        run.grant.check(&self.plugin_review, &Scope { follow: run.offer.follow, target: self.scene_target()?, region: run.region })
    }

    pub fn tracking_step(&self, run: Run, anchor: Option<pin::Centers>, wake: impl FnOnce() + Send + 'static) -> Result<PreviewTask<Run>, String> {
        self.check_tracking_run(&run)?;
        let footage = self.review_footage();
        let digest = run.offer.tool.status.digest.clone();
        PreviewTask::start_reviewed(
            &digest,
            move |stop| {
                let request = run.grant.cancellation().for_request(stop.clone())?;
                let reader = CancellableFootage { inner: footage.as_ref(), cancel: stop };
                run.step(&reader, anchor, || request.is_cancelled())
            },
            wake,
        )
    }

    pub fn apply_tracking(&mut self, run: Run) -> Result<(), String> {
        self.check_tracking_run(&run)?;
        let pins = run.pins()?;
        run.grant.finish(&self.plugin_review, &Scope { follow: run.offer.follow, target: self.scene_target()?, region: run.region }, &run.ticket)?;
        self.bake_tracking(&run.offer, pins)
    }

    fn bake_tracking(&mut self, offer: &Offer, pins: Vec<pin::Quad>) -> Result<(), String> {
        let target = &offer.target;
        let id = *target.layers.last().ok_or("No destination.")?;
        if let Some(follow) = offer.follow {
            let fresh = self.position_tracking_offer()?;
            if fresh.target != *target || fresh.follow != Some(follow) || fresh.times != offer.times || follow.destination != id {
                return Err("Tracking layers changed. Review again.".into());
            }
            let positions = follow.positions(&pins)?;
            return self
                .edit("Bake Tracked Position", None, |project, _| {
                    let p = project
                        .comp_mut(target.comp)
                        .and_then(|c| c.layer_mut(id))
                        .and_then(|l| l.props.prop_mut("transform/position"))
                        .ok_or_else(|| super::bad("plugin.package.open", "Missing Position."))?;
                    for ((_, t), v) in offer.times.iter().zip(positions) {
                        let mut key = Keyframe::new(*t, Value::Vec3(v));
                        key.spatial_auto = false;
                        p.keys.push(key);
                    }
                    Ok(())
                })
                .map_err(|e| e.to_string());
        }
        let spec = effectcraft_effects::find("ec.distort.cornerpin").ok_or("Corner Pin is unavailable.")?;
        self.edit("Bake Corner Pin", None, |project, _| {
            let mut group = effectcraft_effects::instantiate(spec, &mut Ids(&mut project.next_id), spec.name, offer.size.map(f64::from));
            for ((_, time), quad) in offer.times.iter().zip(pins) {
                for (name, point) in ["ul", "ur", "lr", "ll"].into_iter().zip(quad) {
                    let p = group.get_mut(name).ok_or_else(|| super::bad("plugin.package.open", "Missing corner control."))?;
                    p.keys.push(Keyframe::new(*time, Value::Vec2(point)));
                }
            }
            let fx = project
                .comp_mut(target.comp)
                .and_then(|c| c.layer_mut(id))
                .and_then(|l| l.props.sub_mut("effects"))
                .ok_or_else(|| super::bad("plugin.package.open", "Missing destination."))?;
            fx.children.push(group.into());
            Ok(())
        })
        .map_err(|e| e.to_string())
    }
}

impl Run {
    pub fn count(&self) -> usize {
        self.crops.len()
    }
    pub fn needs_anchor(&self) -> Option<&str> {
        match &self.state {
            State::Anchor(msg) => Some(msg),
            _ => None,
        }
    }
    pub fn following(&self) -> bool {
        matches!(self.state, State::Following(_))
    }
    pub fn crop(&self, index: usize) -> Option<&[u8]> {
        self.crops.get(index).map(Vec::as_slice)
    }

    pub fn stabilized_crop(&self, index: usize) -> Result<([usize; 2], Vec<u8>), String> {
        if !self.offer.stabilize {
            return Err("Choose stabilization.".into());
        }
        self.output(index)?;
        let warp = self.frame(index)?.transform.placement;
        let bytes = self.crop(index).ok_or("Missing crop.")?;
        let [w, h] = self.region.size.map(|n| n as usize);
        let stride = w.max(h).div_ceil(320);
        let size = [w.div_ceil(stride), h.div_ceil(stride)];
        let mut rgba = Vec::with_capacity(size[0] * size[1] * 4);
        for y in (0..h).step_by(stride) {
            for x in (0..w).step_by(stride) {
                let pixel = warp.map([x as f64, y as f64]).and_then(|[u, v]| {
                    let (a, b) = (u.round() as i32, v.round() as i32);
                    if a < 0 || b < 0 || a >= w as i32 || b >= h as i32 {
                        return None;
                    }
                    let l = bytes[b as usize * w + a as usize];
                    Some([l, l, l, 255])
                });
                rgba.extend_from_slice(&pixel.unwrap_or([0; 4]));
            }
        }
        Ok((size, rgba))
    }

    fn step(mut self, reader: &dyn FootageSource, anchor: Option<pin::Centers>, cancelled: impl Fn() -> bool) -> Result<Self, String> {
        let stopped = || cancelled() || self.ticket.is_cancelled();
        if stopped() {
            return Err("Cancelled.".into());
        }
        let [w, h] = self.region.size;
        let plane = |bytes| Plane::new(w as usize, h as usize, bytes).map_err(|e| format!("{e:?}"));
        let result = match self.state {
            State::First | State::Following(_) if anchor.is_none() && self.count() < self.region.count => {
                let offer = &self.offer;
                let Some(ItemKind::Footage(f)) = offer.target.project.item(offer.item).map(|i| &i.kind) else { return Err("Missing source.".into()) };
                let time = offer.times[self.count()].0;
                if stopped() {
                    return Err("Cancelled.".into());
                }
                let image = reader.frame(offer.item, f, time).ok_or("Could not decode the selected video.")?;
                if [image.width, image.height] != offer.size {
                    return Err("Source resolution changed.".into());
                }
                let [left, top] = self.region.origin;
                let mut bytes = Vec::with_capacity((w * h) as usize);
                for y in top..top + h {
                    if stopped() {
                        return Err("Cancelled.".into());
                    }
                    for x in left..left + w {
                        let [r, g, b, _] = image.get(x.into(), y.into());
                        bytes.push(((0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0., 1.) * 255.).round() as u8);
                    }
                }
                self.crops.push(bytes);
                self.anchors.push(None);
                let State::Following(session) = self.state else {
                    self.state = State::Anchor("Choose four textured points clockwise from the upper left.".into());
                    return Ok(self);
                };
                (*session).push(Some(plane(self.crops.last().ok_or("Missing crop.")?)?), None, stopped)
            }
            State::Anchor(_) => {
                let centers = anchor.ok_or("Review four points.")?;
                *self.anchors.last_mut().ok_or("Missing frame.")? = Some(centers);
                let reference = self.anchors[0].ok_or("Missing reference.")?;
                let mut result = pin::Session::start(plane(&self.crops[0])?, reference, self.offer.radius.into(), stopped);
                for (crop, &anchor) in self.crops.iter().zip(&self.anchors).skip(1) {
                    let frame = plane(crop)?;
                    result = result.and_then(|s| s.push(Some(frame), anchor, stopped));
                }
                result
            }
            _ => return Err("No read authorized for this step.".into()),
        };
        if stopped() {
            return Err("Cancelled.".into());
        }
        self.state = match result {
            Err(e) => State::Anchor(format!("Review all four points · {e:?}")),
            Ok(s) if s.loss().is_some() => {
                let reason = match s.loss() {
                    Some(pin::Loss::Feature { corner, confidence }) => format!("Point {} · confidence {confidence:.2}", corner + 1),
                    _ => "Invalid geometry".into(),
                };
                State::Anchor(format!("Lost · {reason}. Reset all four points here."))
            }
            Ok(s) if self.crops.len() < self.region.count => State::Following(Box::new(s)),
            Ok(s) => {
                let solve = s.finish();
                let plan = solve.plan(&[], stopped).map_err(|e| format!("{e:?}"))?;
                State::Review { solve, plan, keys: vec![] }
            }
        };
        Ok(self)
    }

    pub fn correct(&mut self, frame: usize, corner: usize, offset: Option<[f64; 2]>) -> Result<(), String> {
        let State::Review { solve, keys, plan } = &mut self.state else { return Err("Finish tracking first.".into()) };
        if frame >= self.region.count || corner >= 4 || self.ticket.is_cancelled() {
            return Err("Invalid correction target.".into());
        }
        let mut next = keys.clone();
        next.retain(|k| (k.frame, k.corner) != (frame, corner));
        if let Some(offset) = offset {
            next.push(pin::Key { frame, corner, offset });
        }
        next.sort_by_key(|k| (k.frame, k.corner));
        *plan = solve.plan(&next, || self.ticket.is_cancelled()).map_err(|e| format!("{e:?}"))?;
        *keys = next;
        Ok(())
    }

    /// Offset on the evaluated curve, including frames without a key.
    pub fn evaluated_offset(&self, frame: usize, corner: usize) -> Option<[f64; 2]> {
        let sample = self.frame(frame).ok()?;
        let [x, y] = *sample.measured.get(corner)?;
        let [u, v] = sample.corrected[corner];
        Some([u - x, v - y])
    }

    pub fn correction(&self, frame: usize, corner: usize) -> Option<[f64; 2]> {
        let State::Review { keys, .. } = &self.state else { return None };
        keys.iter().find(|k| (k.frame, k.corner) == (frame, corner)).map(|k| k.offset)
    }

    fn frame(&self, index: usize) -> Result<&pin::Frame, String> {
        let State::Review { plan, .. } = &self.state else { return Err("Finish tracking first.".into()) };
        plan.seek(index).ok_or("Outside the tracked range.")?.map_err(|loss| format!("Frame {index} · {loss:?}. Adjust the correction."))
    }

    pub fn features(&self, index: usize) -> Result<(pin::Quad, String), String> {
        let frame = self.frame(index)?;
        let confidence = frame.evidence.map(|e| match e {
            craft_plugin_review::field::tracking::Evidence::Manual => "manual".into(),
            craft_plugin_review::field::tracking::Evidence::Matched { confidence } => format!("{confidence:.2}"),
        });
        Ok((frame.corrected, format!("{:.4} s · confidence {}", self.offer.times[index].0.seconds(), confidence.join(" / "))))
    }

    pub fn output(&self, index: usize) -> Result<pin::Quad, String> {
        let frame = self.frame(index)?;
        let [x, y] = self.region.origin.map(|v| f64::from(v) + 0.5);
        if !self.offer.stabilize {
            if frame.corrected.iter().any(|p| p.iter().enumerate().any(|(i, &v)| v < 0. || v > f64::from(self.region.size[i] - 1))) {
                return Err(format!("Correction leaves the approved crop at frame {index}."));
            }
            return Ok(frame.corrected.map(|[u, v]| [u + x, v + y]));
        }
        let [w, h] = self.offer.size.map(f64::from);
        let warp = frame.transform.stabilization;
        let unsafe_warp = || format!("Unsafe full-frame stabilization at frame {index}.");
        warp.matrix_for([-x, -y], [w - x, h - y]).ok_or_else(unsafe_warp)?;
        frame.transform.placement.matrix_for([-x, -y], [w - x, h - y]).ok_or_else(unsafe_warp)?;
        let mut points = [[0., 0.], [w, 0.], [w, h], [0., h]];
        for point in &mut points {
            let [u, v] = warp.map([point[0] - x, point[1] - y]).ok_or_else(unsafe_warp)?;
            if u.abs() > 2. * w || v.abs() > 2. * h {
                return Err(unsafe_warp());
            }
            *point = [u + x, v + y];
        }
        Ok(points)
    }

    pub fn pins(&self) -> Result<Vec<pin::Quad>, String> {
        (0..self.region.count).map(|i| self.output(i)).collect()
    }
}

mod position;
use position::Follow;
mod data;
pub use data::{TrackExport, TrackPreview};

#[cfg(test)]
mod tests;
