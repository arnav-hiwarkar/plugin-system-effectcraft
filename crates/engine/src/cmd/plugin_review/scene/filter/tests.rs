use super::super::Command;
use super::*;
use craft_plugin_review::tool::Tool;
use serde_json::json;

fn fixture() -> Session {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Key","width":64,"height":32,"duration":3,"frameRate":30})).unwrap();
    s.execute("layer.newSolid", json!({"color":[0,1,0]})).unwrap();
    s.state.selected_layers = vec![s.active_comp().unwrap().layers[0].id];
    let filter = Filter::ChromaKey { screen: [0., 1., 0.], tolerance: 0.1, softness: 0.4, refine: 0., despill: 1. };
    let tool =
        Tool { schema: "craft.tool.1".into(), id: "studio.example.key".into(), title: "Key".into(), version: [1, 0, 0], command: Command::Filter(filter) };
    s.plugin_review_import(&tool.pack().unwrap()).unwrap();
    s
}

fn proposal(s: &Session) -> (Permission, Preview) {
    let scene = s.scene_offer().unwrap();
    let p = s.enable_scene(&scene).unwrap();
    let Command::Filter(filter) = scene.offer.tool.command else { panic!() };
    let ticket = p.grant.begin(&s.plugin_review, &scene.target).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (wipe::Staged { project, frames, images, summary }, filter_files) = job(s, scene.target, filter)(stop, &|| ticket.is_cancelled()).unwrap();
    (p, Preview { filter_files, ticket, project, frames, images, summary, output: None })
}

#[test]
fn key_preview_matches_reopened_alpha_and_strength_is_editable() {
    let mut s = fixture();
    let before = s.project.clone();
    let cid = s.active_comp_id().unwrap();
    let (p, v) = proposal(&s);
    assert!(Arc::ptr_eq(&before, &s.project));
    let (size, rgba) = v.wipe_image(0).unwrap();
    assert_eq!(size, [64, 32]);
    assert!(rgba.chunks_exact(4).all(|p| p[3] == 0));
    s.apply_scene(p, v).unwrap();
    let mut saved = effectcraft_project::Project::from_json(&s.project.to_json()).unwrap();
    for strength in [100., 50., 0.] {
        let fx = saved.comp_mut(cid).unwrap().layers[0].props.sub_mut("effects").unwrap().sub_mut(ID).unwrap();
        fx.get_mut("mix").unwrap().value = Value::Scalar(strength);
        let img = effectcraft_render::render_frame(&saved, cid, Tick::ZERO, 1.);
        assert!(!img.data.is_empty());
        assert!(img.data.iter().all(|p| (p[3] - (1. - strength as f32 / 100.)).abs() < 0.005 && (p[1] - p[3]).abs() < 0.005));
    }
    assert!(s.undo());
    assert_eq!(before.comp(cid), s.active_comp());
}

#[test]
fn cancelled_stale_and_replaced_previews_cannot_apply() {
    let mut s = fixture();
    let before = s.project.clone();
    let (p, v) = proposal(&s);
    p.cancel();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    let _later = p.grant.begin(&s.plugin_review, &s.scene_target().unwrap()).unwrap();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    let bytes = s.scene_offer().unwrap().offer.tool.pack().unwrap();
    s.plugin_review_import(&bytes).unwrap();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    s.state.selected_layers.clear();
    assert!(s.apply_scene(p, v).is_err());
    assert!(s.scene_offer().is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
}

#[test]
fn rejects_unsupported_sources_and_direct_insertion() {
    let mut s = fixture();
    let cid = s.active_comp_id().unwrap();
    assert!(effectcraft_effects::consent_only(ID).is_some());
    assert!(s.execute("effect.apply", json!({"effect":ID})).is_err());
    let before = s.project.clone();
    for i in 0..5 {
        s.project = before.clone();
        let project = Arc::make_mut(&mut s.project);
        let layer = &mut project.comp_mut(cid).unwrap().layers[0];
        match i {
            0 => layer.switches.adjustment = true,
            1 => layer.switches.locked = true,
            2 => layer.switches.effects = false,
            3 => project.settings.working_space = Some(ColorSpace::DisplayP3),
            _ => project.settings.color_engine = effectcraft_project::ColorEngine::Ocio,
        }
        assert!(s.scene_offer().is_err());
    }
    assert!(admit(&before.settings, false, [4096., 2161.]).is_err());
}

fn footage_fixture() -> (Session, tempfile::TempDir, std::path::PathBuf) {
    let mut s = fixture();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("key.png");
    image::RgbaImage::from_pixel(64, 32, image::Rgba([0, 255, 0, 255])).save(&path).unwrap();
    let cid = s.active_comp_id().unwrap();
    let project = Arc::make_mut(&mut s.project);
    let layer = &mut project.comp_mut(cid).unwrap().layers[0];
    let item = layer.source.item().unwrap();
    layer.source = LayerSource::Footage { item };
    project.item_mut(item).unwrap().kind = ItemKind::Footage(effectcraft_media::probe(&path).unwrap());
    s.footage = Arc::new(effectcraft_media::MediaPool::new());
    (s, dir, path)
}

fn checked_apply(s: &Session, p: Permission, v: Preview) -> FilterApply {
    let (tx, rx) = std::sync::mpsc::channel();
    let task = s
        .apply_filter(p, v, move || {
            let _ = tx.send(());
        })
        .unwrap();
    rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
    task
}

#[test]
fn media_check_commits_only_once_to_the_original_selection() {
    let (mut s, _dir, _) = footage_fixture();
    let before = s.project.clone();
    let (p, v) = proposal(&s);
    let mut task = checked_apply(&s, p, v);
    let selected = std::mem::take(&mut s.state.selected_layers);
    assert!(task.poll(&mut s).unwrap().is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
    drop(task);
    s.state.selected_layers = selected;
    let (p, v) = proposal(&s);
    let mut task = checked_apply(&s, p, v);
    task.poll(&mut s).unwrap().unwrap();
    assert!(task.poll(&mut s).is_none());
    assert!(s.undo());
    assert_eq!(s.active_comp(), before.comp(s.active_comp_id().unwrap()));
}

#[test]
fn media_requires_a_current_read_at_preview_and_apply() {
    let (mut s, _dir, path) = footage_fixture();
    let before = s.project.clone();
    let (p, v) = proposal(&s);
    assert!(v.needs_filter_check());
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    std::fs::write(path, b"changed").unwrap();
    let mut task = checked_apply(&s, p, v);
    assert_eq!(task.poll(&mut s).unwrap().unwrap_err(), CHANGED);
    assert!(Arc::ptr_eq(&before, &s.project));
    let scene = s.scene_offer().unwrap();
    let Command::Filter(filter) = scene.offer.tool.command else { panic!() };
    assert!(job(&s, scene.target, filter)(Arc::new(AtomicBool::new(false)), &|| false).is_err());
}

struct PartialBlend(String);

impl effectcraft_render::FootageSource for PartialBlend {
    fn recording(&self, log: &ReadLog, f: &mut dyn FnMut()) {
        f();
        log.note(effectcraft_render::reads::ReadFile::new(self.0.as_str(), FileStamp::native(&self.0).unwrap()));
    }

    fn frame(&self, _: effectcraft_project::ItemId, file: &effectcraft_project::Footage, at: Tick) -> Option<Arc<effectcraft_raster::Image>> {
        (at < file.frame_rate.tick_of(1)).then(|| Arc::new(effectcraft_raster::Image::new(64, 32)))
    }
}

#[test]
fn a_missing_blend_neighbor_cannot_be_replaced_by_the_fallback_frame() {
    let (mut s, _dir, path) = footage_fixture();
    let cid = s.active_comp_id().unwrap();
    let project = Arc::make_mut(&mut s.project);
    let comp = project.comp_mut(cid).unwrap();
    comp.enable_frame_blending = true;
    let rate = comp.frame_rate;
    let layer = &mut comp.layers[0];
    layer.switches.frame_blend = effectcraft_project::FrameBlend::FrameMix;
    layer.start_time = Tick(-rate.tick_of(1).0 / 2);
    let item = layer.source.item().unwrap();
    let ItemKind::Footage(file) = &mut project.item_mut(item).unwrap().kind else { panic!() };
    file.kind = FootageKind::Video;
    file.frame_rate = rate;
    file.duration = rate.tick_of(20);
    s.footage = Arc::new(PartialBlend(path.to_str().unwrap().into()));
    let scene = s.scene_offer().unwrap();
    let Command::Filter(filter) = scene.offer.tool.command else { panic!() };
    let result = job(&s, scene.target, filter)(Arc::new(AtomicBool::new(false)), &|| false);
    assert_eq!(result.err().unwrap(), "Incomplete footage blend.");
}
