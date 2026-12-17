use super::super::{Command, Permission, Preview};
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
    let wipe::Staged { project, frames, images, summary } = job(s, scene.target, filter)(stop, &|| ticket.is_cancelled()).unwrap();
    (p, Preview { ticket, project, frames, images, summary, output: None })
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
