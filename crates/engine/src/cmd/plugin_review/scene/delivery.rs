//! A reviewed, unchecked queue item. No destination resolution or exporter calls.
use super::{Frame, Host, LayerTarget, Project, Tick};
use craft_plugin_review::delivery::{Codec, Delivery, Encoder, Route, Signal, Span, Target};
use effectcraft_project::{
    ColorSpace,
    render_queue::{MovieEncoder, OutputFormat, RenderQueueItem, RenderStatus, Resize, TimeSpan},
};

fn plan(t: &LayerTarget, request: &Delivery) -> Result<(RenderQueueItem, String), String> {
    request.validate()?;
    let project = &t.project;
    let c = project.comp(t.comp).ok_or("Missing composition.")?;
    let rate = c.frame_rate;
    if c.pixel_aspect != 1.0 || rate.num <= 0 || rate.den <= 0 || c.duration <= Tick::ZERO {
        return Err("Choose a square-pixel composition with a positive rate and duration.".into());
    }
    // An unmanaged project ignores output_space. sRGB shares the MP4 tags but
    // does not use the Rec. 709 transfer curve.
    if project.settings.working_space.and(project.settings.output_space) != Some(ColorSpace::Rec709) || request.signal != Signal::Rec709 {
        return Err("Use a managed project with Rec. 709 output and a Rec. 709 package. HDR needs verified hardware.".into());
    }
    if request.encoder == Encoder::RequireHardware {
        return Err("This review cannot verify hardware for the exact size, rate and codec.".into());
    }
    let boundary = |tick: Tick| -> Result<u32, String> {
        let f = rate.frame_at(tick);
        if tick < Tick::ZERO || rate.tick_of(f) != tick {
            return Err("Align the work area to composition frame boundaries.".into());
        }
        u32::try_from(f).map_err(|_| "Frame index outside the supported range.".into())
    };
    // Count all frame starts before duration, including a partial final frame.
    let last = rate.frame_at(c.duration);
    let frames = u32::try_from(last)
        .ok()
        .and_then(|n| n.checked_add(u32::from(rate.tick_of(last) < c.duration)))
        .ok_or("Composition duration outside the supported range.")?;
    let work_area = match request.range {
        Span::Trim { .. } => None,
        Span::WorkArea {} => {
            let (a, b) = c.work_area;
            if b > c.duration {
                return Err("Move the work area inside the composition.".into());
            }
            Some(boundary(a)?..boundary(b)?)
        }
    };
    // The engine's Exporter exposes formats only. The review has no verified
    // hardware route. PreferHardware explicitly permits this disclosed fallback.
    let proposal = request.propose(&Target { host: Host::EffectCraft, frames, work_area, signal: Signal::Rec709, hardware_available: false })?;
    if proposal.route != Route::BuiltIn {
        return Err("Only the built-in software encoder can be reviewed.".into());
    }
    let id = project.render_queue.iter().map(|item| item.id).max().unwrap_or(0).checked_add(1).ok_or("No render queue item IDs remain.")?;
    let mut item = RenderQueueItem::new(id, t.comp);
    item.render = false;
    item.status = RenderStatus::Unqueued;
    let range = proposal.frames;
    let start = rate.tick_of(i64::from(range.start));
    let end = rate.tick_of(i64::from(range.end));
    if end > c.duration {
        return Err("The trim ends beyond the composition. Choose a complete final frame.".into());
    }
    item.settings.time_span = TimeSpan::Custom { start, end };
    item.output.output.clear();
    item.output.include_project_link = false;
    item.output.encoder = MovieEncoder::BuiltIn;
    item.output.format = match request.codec {
        Codec::H264 => OutputFormat::H264,
        Codec::Hevc => OutputFormat::Hevc,
    };
    let size = (request.width, request.height);
    item.output.resize = Resize { enabled: size != (c.width, c.height), width: size.0, height: size.1, lock_aspect: false, ..Default::default() };
    if item.output.output_size(c, &item.settings) != size
        || item.settings.first_frame(c) != i64::from(range.start)
        || item.settings.frame_count(c) != u64::from(range.end - range.start)
    {
        return Err("Native settings cannot preserve this size or frame range.".into());
    }
    let encoder =
        if request.encoder == Encoder::PreferHardware { "Built-in software fallback (hardware preferred but unverified)" } else { "Built-in software" };
    let source = if matches!(request.range, Span::WorkArea {}) { "Work area snapshot" } else { "Trim" };
    let resize = if item.output.resize.enabled { " · stretch to fit" } else { "" };
    let description = format!(
        "{} · composition #{} · {} × {} → {} × {}{resize}\nMP4 · {} · Rec. 709 · {encoder} · {} kbps · audio Auto\n{source} · frames [{}, {}) · {} frames at {}/{} fps",
        request.name,
        t.comp.0,
        c.width,
        c.height,
        size.0,
        size.1,
        item.output.format.label(),
        item.output.bitrate_kbps,
        range.start,
        range.end,
        range.end - range.start,
        rate.num,
        rate.den
    );
    Ok((item, description))
}

pub(super) fn describe(t: &LayerTarget, request: &Delivery) -> Result<String, String> {
    plan(t, request).map(|(_, description)| description)
}

pub(super) fn stage(t: &LayerTarget, request: &Delivery) -> Result<(Project, Vec<Frame>, String), String> {
    let (item, _) = plan(t, request)?;
    let summary = format!(
        "Append unchecked item #{} · destination empty · no render. Choose Output To, check the item and render separately. Recheck project color and frame rate before rendering.",
        item.id
    );
    let mut project = (*t.project).clone();
    project.render_queue.push(item);
    Ok((project, vec![], summary))
}
