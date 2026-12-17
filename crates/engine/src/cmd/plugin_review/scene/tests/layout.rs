use super::*;
use craft_plugin_review::{
    delivery::{Codec, Delivery, Encoder, Signal, Span},
    field::guides::Guides,
};
use effectcraft_project::{
    ColorSpace, Guide,
    render_queue::{MovieEncoder, OutputFormat, RenderStatus, TimeSpan},
};

fn movie() -> Delivery {
    Delivery {
        name: "Review-1".into(),
        width: 192,
        height: 108,
        codec: Codec::H264,
        signal: Signal::Rec709,
        encoder: Encoder::Software,
        range: Span::Trim { start: 7, end: 24 },
    }
}

fn grid() -> Command {
    Command::Guides(Guides {
        columns: 2,
        rows: 2,
        column_gutter_px: 0.,
        row_gutter_px: 0.,
        margins_px: Default::default(),
        baseline: None,
        action_safe_percent: None,
        title_safe_percent: None,
    })
}

fn composition(command: Command) -> Session {
    let mut s = fixture(command);
    s.state.selected_layers.clear();
    let settings = &mut Arc::make_mut(&mut s.project).settings;
    settings.working_space = Some(ColorSpace::Rec709);
    settings.output_space = Some(ColorSpace::Rec709);
    s
}

#[test]
fn reviewed_trim_has_no_destination_no_dispatch_and_one_undo() {
    let mut s = composition(Command::Delivery(movie()));
    let before = s.project.clone();
    let (p, preview) = proposal(&s);
    assert!(Arc::ptr_eq(&before, &s.project));
    assert!(preview.frames().is_empty());
    s.apply_scene(p, preview).unwrap();
    assert!(!s.is_rendering());
    let item = s.project.render_queue.last().unwrap();
    let c = s.active_comp().unwrap();
    assert!(!item.render && !item.is_queued() && item.status == RenderStatus::Unqueued);
    assert!(item.output.output.is_empty() && item.extra_outputs.is_empty());
    assert!(!item.output.include_project_link);
    assert_eq!(item.output.format, OutputFormat::H264);
    assert_eq!(item.output.encoder, MovieEncoder::BuiltIn);
    assert_eq!(item.output.output_size(c, &item.settings), (192, 108));
    assert_eq!(item.settings.first_frame(c), 7);
    assert_eq!(item.settings.frame_count(c), 17);
    assert!(s.undo());
    assert_eq!(before.render_queue, s.project.render_queue);
}

#[test]
fn work_area_is_frozen_and_fallback_is_disclosed() {
    let mut s = composition(Command::Delivery(Delivery { range: Span::WorkArea {}, codec: Codec::Hevc, encoder: Encoder::PreferHardware, ..movie() }));
    let id = s.active_comp_id().unwrap();
    let c = Arc::make_mut(&mut s.project).comp_mut(id).unwrap();
    let start = c.frame_rate.tick_of(3);
    let end = c.frame_rate.tick_of(4);
    c.work_area = (start, end);
    let (p, preview) = proposal(&s);
    assert!(p.scene.description.contains("fallback"));
    let item = preview.project.render_queue.last().unwrap();
    assert_eq!(item.output.format, OutputFormat::Hevc);
    assert_eq!(item.output.encoder, MovieEncoder::BuiltIn);
    assert_eq!(item.settings.time_span, TimeSpan::Custom { start, end });
    Arc::make_mut(&mut s.project).comp_mut(id).unwrap().work_area.0 = start + Tick(1);
    assert!(s.apply_scene(p, preview).is_err());
    assert!(s.scene_offer().is_err());
    assert!(s.project.render_queue.is_empty());
}

#[test]
fn no_clamping_unmanaged_output_or_hardware_substitution() {
    for request in [
        Delivery { range: Span::Trim { start: 89, end: 91 }, ..movie() },
        Delivery { encoder: Encoder::RequireHardware, ..movie() },
        Delivery { encoder: Encoder::RequireHardware, codec: Codec::Hevc, signal: Signal::Rec2100Pq, ..movie() },
    ] {
        assert!(composition(Command::Delivery(request)).scene_offer().is_err());
    }
    let mut s = composition(Command::Delivery(movie()));
    Arc::make_mut(&mut s.project).settings.working_space = None;
    assert!(s.scene_offer().is_err());
    let settings = &mut Arc::make_mut(&mut s.project).settings;
    settings.working_space = Some(ColorSpace::Rec709);
    settings.output_space = Some(ColorSpace::Srgb);
    assert!(s.scene_offer().is_err());
}

#[test]
fn guide_preview_skips_percent_duplicate_and_undo_preserves_original() {
    let mut s = composition(grid());
    let id = s.active_comp_id().unwrap();
    let original = Guide { vertical: true, position: 50., percent: true };
    Arc::make_mut(&mut s.project).comp_mut(id).unwrap().guides.push(original);
    let before = s.project.clone();
    let (p, preview) = proposal(&s);
    assert!(Arc::ptr_eq(&before, &s.project));
    let lines = &preview.frames()[0].lines;
    assert!(lines.contains(&vec![[0., 64.], [128., 64.]]));
    assert!(!lines.contains(&vec![[64., 0.], [64., 128.]]));
    s.apply_scene(p, preview).unwrap();
    let guides = &s.active_comp().unwrap().guides;
    assert_eq!(guides[0], original);
    assert!(guides[1..].iter().all(|g| !g.percent));
    assert_eq!(guides.iter().filter(|g| g.vertical && g.px(128, 128) == 64.).count(), 1);
    let scene = s.scene_offer().unwrap();
    assert!(stage(&scene.target, &scene.offer.tool.command, false, &|| false).is_err());
    assert!(s.undo());
    assert_eq!(s.active_comp(), before.comp(id));
}

#[test]
fn cancellation_and_package_replacement_leave_both_targets_untouched() {
    for command in [grid(), Command::Delivery(movie())] {
        let mut s = composition(command);
        let before = s.project.clone();
        let (p, preview) = proposal(&s);
        p.cancel();
        assert!(s.apply_scene(p, preview).is_err());
        let (p, preview) = proposal(&s);
        s.plugin_review_clear();
        assert!(s.apply_scene(p, preview).is_err());
        assert!(Arc::ptr_eq(&before, &s.project));
    }
}
