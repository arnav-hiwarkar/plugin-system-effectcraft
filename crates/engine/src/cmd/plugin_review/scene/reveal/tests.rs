use super::super::{Command, Permission, Preview};
use super::*;
use craft_plugin_review::tool::Tool;
use serde_json::json;

fn fixture() -> Session {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Reveal","width":64,"height":32,"duration":3,"frameRate":30})).unwrap();
    s.execute("layer.newSolid", json!({"color":[1,0,0]})).unwrap();
    s.state.selected_layers = vec![s.active_comp().unwrap().layers[0].id];
    let reveal = Reveal { seeds: vec![[0.25, 0.5]], ..Default::default() };
    let tool = Tool {
        schema: "craft.tool.1".into(),
        id: "studio.example.reveal".into(),
        title: "Reveal".into(),
        version: [1, 0, 0],
        command: Command::Reveal(reveal),
    };
    s.plugin_review_import(&tool.pack().unwrap()).unwrap();
    s
}

fn preview(s: &Session, p: &Permission) -> Result<Preview, String> {
    let Command::Reveal(settings) = &p.scene.offer.tool.command else { panic!() };
    let ticket = p.grant.begin(&s.plugin_review, &s.scene_target()?)?;
    let run = job(s, p.scene.target.clone(), settings.clone(), p.reveal_file);
    let (wipe::Staged { project, frames, images, summary }, filter_files) = run(Arc::new(AtomicBool::new(false)), &|| ticket.is_cancelled())?;
    Ok(Preview { project, frames, images, summary, filter_files, ticket, output: None })
}

fn proposal(s: &Session) -> (Permission, Preview) {
    let p = s.enable_scene(&s.scene_offer().unwrap()).unwrap();
    let v = preview(s, &p).unwrap();
    (p, v)
}

#[test]
fn masked_islands_match_native_frames_after_reopen_and_keys_stay_editable() {
    let mut s = fixture();
    for x in [4, 36] {
        s.execute("mask.new", json!({"vertices":[[x,4],[x+24,4],[x+24,28],[x,28]],"closed":true})).unwrap();
    }
    let cid = s.active_comp_id().unwrap();
    let before = s.project.clone();
    let times = source(&s.scene_target().unwrap()).unwrap().samples;
    let (p, v) = proposal(&s);
    assert!(Arc::ptr_eq(&before, &s.project));
    let alpha = (0..3)
        .map(|i| {
            let (size, rgba) = v.wipe_image(i).unwrap();
            assert_eq!(size, [64, 32]);
            rgba.chunks_exact(4).map(|p| p[3]).collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let count = |i: usize| alpha[i].iter().filter(|&&a| a > 0).count();
    assert!(count(0) < count(1) && count(1) < count(2));
    assert!(alpha[2][16 * 64 + 16] > 0);
    assert_eq!(alpha[2][16 * 64 + 48], 0);
    s.apply_scene(p, v).unwrap();
    let mut saved = effectcraft_project::Project::from_json(&s.project.to_json()).unwrap();
    let mut export = Renderer::new(&saved, &effectcraft_render::NoFootage, RenderOpts { scale: 1., backend: Backend::Cpu, ..Default::default() });
    export.movie_export = true;
    for (time, expected) in times.into_iter().zip(alpha) {
        let frame = effectcraft_render::render_frame(&saved, cid, time, 1.);
        assert_eq!(frame.data.len(), expected.len());
        assert_eq!(export.comp_frame(cid, time).data, frame.data);
        assert!(frame.data.iter().zip(expected).all(|(pixel, a)| (pixel[3] - f32::from(a) / 255.).abs() < 0.005));
    }
    let fx = saved.comp_mut(cid).unwrap().layers[0].props.sub_mut("effects").unwrap().sub_mut(ID).unwrap();
    fx.get_mut("progress").unwrap().keys[1].value = Value::Scalar(0.);
    assert!(effectcraft_render::render_frame(&saved, cid, times[2], 1.).data.iter().all(|px| px[3] == 0.));
    assert!(s.undo());
    assert_eq!(s.active_comp(), before.comp(cid));
}

#[test]
fn consent_cancellation_and_selection_bind_the_edit() {
    let mut s = fixture();
    assert!(s.execute("effect.apply", json!({"effect":ID})).is_err());
    let before = s.project.clone();
    let (p, v) = proposal(&s);
    p.cancel();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    s.state.selected_layers.clear();
    assert!(s.apply_scene(p, v).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
}

#[test]
fn reject_blocked_seed_and_unapproved_dependencies() {
    let mut s = fixture();
    s.execute("mask.new", json!({"vertices":[[40,4],[60,4],[60,20],[40,20]],"closed":true})).unwrap();
    let p = s.enable_scene(&s.scene_offer().unwrap()).unwrap();
    assert!(preview(&s, &p).is_err());
    let cid = s.active_comp_id().unwrap();
    let before = s.project.clone();
    for i in 0..4 {
        s.project = before.clone();
        let l = &mut Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layers[0];
        match i {
            0 => l.switches.adjustment = true,
            1 => l.parent = Some(l.id),
            2 => l.switches.motion_blur = true,
            _ => l.switches.locked = true,
        }
        assert!(s.scene_offer().is_err());
    }
}

#[test]
fn changed_png_requires_fresh_approval_and_cannot_skip_the_apply_check() {
    let mut s = fixture();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reveal.png");
    image::RgbaImage::from_pixel(64, 32, image::Rgba([255, 0, 0, 128])).save(&path).unwrap();
    let cid = s.active_comp_id().unwrap();
    let project = Arc::make_mut(&mut s.project);
    let layer = &mut project.comp_mut(cid).unwrap().layers[0];
    let item = layer.source.item().unwrap();
    layer.source = LayerSource::Footage { item };
    project.item_mut(item).unwrap().kind = ItemKind::Footage(effectcraft_media::probe(&path).unwrap());
    s.footage = Arc::new(effectcraft_media::MediaPool::new());
    let before = s.project.clone();
    let (p, v) = proposal(&s);
    assert!(v.needs_filter_check());
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    std::fs::write(&path, b"changed").unwrap();
    assert!(filter::verify(&v.filter_files, &|| false).is_err());
    assert!(preview(&s, &p).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
}
