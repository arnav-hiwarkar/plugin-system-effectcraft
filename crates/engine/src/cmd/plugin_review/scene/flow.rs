//! Read one approved shot in presentation order. Keep only two linear inputs
//! and one result live. The last frame supplies the handle and stays original.
use super::{Frame, ItemKind, LayerSource, LayerTarget, Tick, wipe};
use craft_plugin_review::field::flow::{Flow, Pixel};
use effectcraft_color::{ColorSpace, linear_to_srgb, srgb_to_linear};
use effectcraft_project::{FieldOrder, FlowBake, Footage, FootageKind, FrameBlend, ItemId, VIDEO_EXTENSIONS};
use effectcraft_render::{
    FootageSource,
    reads::{FileStamp, ReadLog},
};
use std::{path::Path, sync::Arc};

struct Shot<'a> {
    item: ItemId,
    movie: &'a Footage,
    times: Vec<(Tick, Tick)>,
}

fn shot(t: &LayerTarget, settings: Flow) -> Result<Shot<'_>, String> {
    let c = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let [id] = t.layers.as_ref() else { return Err("Select one movie layer.".into()) };
    let layer = c.layer(*id).ok_or("Missing movie layer.")?;
    let LayerSource::Footage { item } = layer.source else { return Err("Select a movie layer.".into()) };
    let input = t.project.item(item).ok_or("Missing source item.")?;
    let ItemKind::Footage(f) = &input.kind else { return Err("Select video footage.".into()) };
    let rate = c.frame_rate;
    let sw = &layer.switches;
    if t.project.settings.working_space.is_none() && t.project.settings.working_gamma_24() {
        return Err("Use managed color or unmanaged working gamma 2.2 for sRGB movie motion.".into());
    }
    if f.kind != FootageKind::Video
        || f.missing
        || !f.has_video
        || f.layer.is_some()
        || f.data.is_some()
        || !f.sequence.is_empty()
        || !Path::new(&f.path).extension().is_some_and(|ext| VIDEO_EXTENSIONS.iter().any(|s| ext.eq_ignore_ascii_case(*s)))
        || f.loop_count != 1
        || f.pixel_aspect != 1.
        || c.pixel_aspect != 1.
        || f.fields != FieldOrder::Off
        || rate.num <= 0
        || rate.den <= 0
        || f.frame_rate != rate
        || f.native_rate.is_some_and(|r| r != rate)
        || f.invert_alpha
        || f.linear_light
        || f.preserve_rgb
        || f.color_profile.is_some_and(|space| space != ColorSpace::Srgb)
        || input.proxy.is_some()
        || t.project.item(t.comp).is_none_or(|i| i.proxy.is_some())
    {
        return Err("Choose a progressive square-pixel sRGB movie at composition rate without proxies, looping or interpretation overrides.".into());
    }
    if layer.flow.is_some()
        || sw.locked
        || !sw.video
        || sw.guide
        || sw.adjustment
        || sw.three_d
        || sw.collapse
        || sw.frame_blend != FrameBlend::Off
        || sw.motion_blur
        || layer.stretch != 100.
        || layer.props.get("timeRemap").is_some()
        || c.layers.iter().filter(|l| l.id == *id).count() != 1
    {
        return Err("Use an unlocked visible 2D movie at normal speed without frame blending, motion blur, remapping or a previous motion bake.".into());
    }
    let plan = settings.plan(f.width as usize, f.height as usize)?;
    if plan.output_bytes() * 3 + plan.scratch_bytes() > 104 << 20 {
        return Err("Use a smaller movie for the 104 MiB linear processing budget.".into());
    }
    let first = rate.frame_at(t.time);
    let end = c.work_area.1;
    let count = rate.frame_at(end).saturating_sub(first);
    if t.time < Tick::ZERO
        || t.time < c.work_area.0
        || end > c.duration
        || rate.snap(t.time) != t.time
        || rate.snap(end) != end
        || !(2..=FlowBake::MAX_FRAMES as i64 + 1).contains(&count)
        || count.saturating_sub(1) as usize > FlowBake::MAX_PIXELS / (f.width as usize * f.height as usize)
    {
        return Err(
            "Align playhead and work area end to frames. Include 2–25 frames inside the work area with at most 4,194,304 output pixels plus the final handle."
                .into(),
        );
    }
    let mut times = Vec::new();
    for n in 0..count {
        let at = rate.tick_of(first + n);
        let src = layer.layer_time(at);
        if !layer.is_active_at(at)
            || src < Tick::ZERO
            || src >= f.duration
            || rate.snap(src) != src
            || times.last().is_some_and(|&(_, prev)| rate.frame_at(prev).checked_add(1) != Some(rate.frame_at(src)))
        {
            return Err("Keep every frame inside the layer and movie. Align the movie start to a composition frame.".into());
        }
        times.push((at, src));
    }
    let last = times[count as usize - 1];
    let marked = |at: Tick, start: Tick, finish: Tick| at > start && at <= finish;
    if c.markers.iter().any(|m| marked(m.time, t.time, last.0))
        || layer.markers.iter().any(|m| marked(m.time, times[0].1, last.1))
        || f.markers.iter().any(|m| marked(m.time, times[0].1, last.1))
    {
        return Err("Keep the approved range within one shot. A marker separates these frames.".into());
    }
    Ok(Shot { item, movie: f, times })
}

pub(super) fn describe(t: &LayerTarget, settings: Flow) -> Result<String, String> {
    let s = shot(t, settings)?;
    let f = s.movie;
    let first = f.frame_rate.frame_at(s.times[0].1);
    let last = first + s.times.len() as i64 - 1;
    Ok(format!(
        "Layer #{} · movie #{} · {} × {} · {}\nApprove one continuous shot. Read source frames {first}–{last} inclusive (zero-based). Embed {} straight sRGB RGBA8 frames before effects and transforms. Final frame stays original.\nSearch ±{} px · time {} · shutter {} · minimum speed {} px. Check for unmarked cuts before enabling.",
        t.layer.0,
        s.item.0,
        f.width,
        f.height,
        f.path,
        s.times.len() - 1,
        settings.radius,
        settings.time,
        settings.shutter,
        settings.min_speed
    ))
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Stamp(FileStamp);

pub(super) fn stamp(t: &LayerTarget, settings: Flow) -> Result<Stamp, String> {
    let s = shot(t, settings)?;
    let meta = std::fs::metadata(&s.movie.path).map_err(|_| "Cannot inspect movie.")?;
    if !meta.is_file() || meta.len() == 0 {
        return Err("Choose a nonempty movie file.".into());
    }
    match FileStamp::of_metadata(&meta) {
        stamp @ FileStamp::Native { modified: Some(_), .. } => Ok(Stamp(stamp)),
        _ => Err("Cannot verify movie modification time.".into()),
    }
}

impl Stamp {
    pub(super) fn verify(self, t: &LayerTarget, settings: Flow) -> Result<(), String> {
        if stamp(t, settings)? != self {
            return Err("Movie changed. Review again.".into());
        }
        Ok(())
    }
}

fn read(reader: &dyn FootageSource, s: &Shot<'_>, stamp: Stamp, at: Tick, stop: &dyn Fn() -> bool) -> Result<Vec<Pixel>, String> {
    if stop() {
        return Err("Cancelled.".into());
    }
    let f = s.movie;
    let log = ReadLog::new();
    let mut image = None;
    reader.recording(&log, &mut || image = reader.frame(s.item, f, at));
    if stop() {
        return Err("Cancelled.".into());
    }
    let reads = log.into_files();
    if !reads.is_complete() || reads.len() != 1 || reads.get(&f.path) != Some(stamp.0) || FileStamp::native(&f.path) != Some(stamp.0) {
        return Err("Movie changed or unreadable. Review again.".into());
    }
    let image = image.ok_or("Cannot decode movie frame.")?;
    if (image.width, image.height) != (f.width, f.height) || image.data.len() != f.width as usize * f.height as usize {
        return Err("Movie frame dimensions changed.".into());
    }
    let mut result = Vec::with_capacity(image.data.len());
    for chunk in image.data.chunks(1024) {
        if stop() {
            return Err("Cancelled.".into());
        }
        for mut p in chunk.iter().copied() {
            let a = p[3];
            if !(0.0..=1.0).contains(&a) || p[..3].iter().any(|v| !(0.0..=a).contains(v)) {
                return Err("Use SDR movie pixels with associated alpha.".into());
            }
            if a > 0. {
                for v in &mut p[..3] {
                    *v = srgb_to_linear(*v / a) * a;
                }
            }
            result.push(p);
        }
    }
    Ok(result)
}

pub(super) fn stage(
    t: &LayerTarget,
    settings: Flow,
    stamp: Stamp,
    request: &effectcraft_render::CancellableFootage<'_>,
    stop: &dyn Fn() -> bool,
) -> Result<wipe::Staged, String> {
    if stop() {
        return Err("Cancelled.".into());
    }
    stamp.verify(t, settings)?;
    let s = shot(t, settings)?;
    let f = s.movie;
    let [w, h] = [f.width as usize, f.height as usize];
    let plan = settings.plan(w, h)?;
    let step = w.div_ceil(320).max(h.div_ceil(180));
    let size = [w.div_ceil(step), h.div_ceil(step)];
    let mut bytes = Vec::with_capacity(w * h * 4 * (s.times.len() - 1));
    let mut images = vec![];
    let mut frames = vec![];
    let first = f.frame_rate.frame_at(s.times[0].1);
    if stop() {
        return Err("Cancelled.".into());
    }
    // The scene's no-prefetch view still shares playback's decoder.
    let private = request.inner.private_movie_reader().ok_or("Private movie decoding is unavailable.")?;
    let reader = effectcraft_render::CancellableFootage { inner: private.as_ref(), cancel: request.cancel.clone() };
    let mut current = read(&reader, &s, stamp, s.times[0].1, stop)?;
    for pair in s.times.windows(2) {
        let next = read(&reader, &s, stamp, pair[1].1, stop)?;
        let field = plan.estimate(&current, &next, stop)?;
        if field.is_cut() {
            return Err("Possible cut detected. Shorten the range to one shot.".into());
        }
        let output = field.render(stop)?;
        let mut rgba = Vec::with_capacity(size[0] * size[1] * 4);
        for (y, row) in output.chunks_exact(w).enumerate() {
            if stop() {
                return Err("Cancelled.".into());
            }
            for (x, &[r, g, b, a]) in row.iter().enumerate() {
                let channel = |v: f32| if a > 0. { (linear_to_srgb(v / a).clamp(0., 1.) * 255.).round() as u8 } else { 0 };
                let pixel = [channel(r), channel(g), channel(b), (a * 255.).round() as u8];
                bytes.extend_from_slice(&pixel);
                if y % step == 0 && x % step == 0 {
                    rgba.extend_from_slice(&pixel);
                }
            }
        }
        images.push(wipe::Image { size, rgba });
        frames.push(Frame {
            seconds: pair[0].0.seconds(),
            particles: vec![],
            lines: vec![],
            detail: format!("Movie frame {} toward {}", f.frame_rate.frame_at(pair[0].1), f.frame_rate.frame_at(pair[1].1)),
        });
        current = next;
    }
    stamp.verify(t, settings)?;
    if stop() {
        return Err("Cancelled.".into());
    }
    let mut project = (*t.project).clone();
    let layer = project.comp_mut(t.comp).and_then(|c| c.layer_mut(t.layer)).ok_or("Missing target.")?;
    layer.flow = Some(Arc::new(FlowBake::new(s.item, [f.width, f.height], f.frame_rate, first, bytes)?));
    let summary = format!("{} baked source frames · sRGB thumbnails before layer processing · audio and timing unchanged", frames.len());
    Ok(wipe::Staged { project, frames, images, summary })
}

#[cfg(test)]
mod tests;
