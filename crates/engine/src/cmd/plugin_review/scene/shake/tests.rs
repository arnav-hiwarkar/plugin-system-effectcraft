use super::*;
use craft_plugin_review::tool::Tool;
use effectcraft_project::LayerId;
use serde_json::json;
use std::sync::Arc;

fn fixture(angle: f64) -> Session {
    let mut s = Session::default();
    for name in ["Source", "Stage"] {
        s.execute("comp.new", json!({"name":name,"width":321,"height":181,"duration":4,"frameRate":30})).unwrap();
    }
    let id = LayerId(s.execute("layer.addItem", json!({"item":"Source"})).unwrap()["layer"].as_u64().unwrap());
    s.state.selected_layers = vec![id];
    let cid = s.active_comp_id().unwrap();
    let c = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap();
    c.enable_motion_blur = false;
    c.shutter_angle = 120.;
    c.shutter_phase = -10.;
    c.motion_blur_samples = 8;
    c.layer_mut(id).unwrap().switches.motion_blur = angle == 0.;
    s.set_time(elapsed(500));
    let shake = Shake {
        seed: 1,
        frequency_hz: 20.,
        translation_px: [12., 6.],
        rotation_deg: 1.,
        zoom_percent: 2.,
        margin_px: 2.,
        attack_ms: 101,
        sustain_ms: 500,
        release_ms: 100,
        bed: 1.,
        impulses: vec![],
        shutter_angle: angle,
        motion_blur_samples: 12,
    };
    let tool =
        Tool { schema: "craft.tool.1".into(), id: "studio.example.shake".into(), title: "Shake".into(), version: [1, 0, 0], command: Command::Shake(shake) };
    s.plugin_review_import(&tool.pack().unwrap()).unwrap();
    s
}

fn proposal(s: &Session, blur: bool) -> (Permission, Preview) {
    let scene = s.scene_offer().unwrap();
    let p = if blur { s.enable_shake_with_blur_change(&scene) } else { s.enable_scene(&scene) }.unwrap();
    let ticket = p.grant.begin(&s.plugin_review, &scene.target).unwrap();
    let (project, frames, summary) = super::super::stage(&scene.target, &scene.offer.tool.command, p.change_blur, &|| false).unwrap();
    (p, Preview { filter_files: Default::default(), ticket, project, frames, summary, images: vec![], output: None })
}

#[test]
fn keys_only_preserves_blur_and_round_trips_native_subframes() {
    let mut s = fixture(180.);
    let cid = s.active_comp_id().unwrap();
    let id = s.state.selected_layers[0];
    let before = s.project.clone();
    let start = s.time();
    let (p, preview) = proposal(&s, false);
    assert!(Arc::ptr_eq(&before, &s.project));
    assert_ne!(preview.frames[0].lines, preview.frames[15].lines);
    s.apply_scene(p, preview).unwrap();
    let project = Project::from_json(&s.project.to_file_json().unwrap()).unwrap();
    let c = project.comp(cid).unwrap();
    let l = c.layer(id).unwrap();
    assert!(!l.switches.motion_blur && !c.enable_motion_blur);
    assert_eq!((c.shutter_angle, c.shutter_phase, c.motion_blur_samples), (120., -10., 8));
    for path in ["transform/position", "transform/rotation", "transform/scale"] {
        let keys = &l.props.prop(path).unwrap().keys;
        assert_eq!(keys.first().unwrap().time, start);
        assert_eq!(keys.last().unwrap().time, start + elapsed(701));
        assert!(keys.iter().any(|k| k.time == start + elapsed(101)));
        assert!(keys.windows(2).all(|pair| pair[0].time < pair[1].time));
        assert!(keys.iter().all(|k| !k.spatial_auto));
    }
    assert_eq!(l.props.prop("transform/position").unwrap().keys[0].value, Value::Vec3([160.5, 90.5, 0.]));
    assert!(s.scene_offer().is_err());
    assert!(s.undo());
    assert_eq!(before.comp(cid), s.active_comp());
}

#[test]
fn explicit_blur_and_keys_share_one_undo_and_zero_only_disables_layer() {
    for angle in [180., 0.] {
        let mut s = fixture(angle);
        let before = s.project.clone();
        let id = s.state.selected_layers[0];
        let (p, preview) = proposal(&s, true);
        s.apply_scene(p, preview).unwrap();
        let c = s.active_comp().unwrap();
        assert_eq!(c.layer(id).unwrap().switches.motion_blur, angle > 0.);
        assert_eq!(c.enable_motion_blur, angle > 0.);
        assert_eq!((c.shutter_angle, c.shutter_phase, c.motion_blur_samples), if angle > 0. { (180., -90., 12) } else { (120., -10., 8) });
        assert!(s.undo());
        assert_eq!(before.comp(s.active_comp_id().unwrap()), s.active_comp());
    }
}

#[test]
fn cancel_and_stale_selection_discard_the_whole_move() {
    let mut s = fixture(180.);
    let before = s.project.clone();
    let (p, preview) = proposal(&s, true);
    p.cancel();
    assert!(s.apply_scene(p, preview).is_err());
    let (p, preview) = proposal(&s, true);
    s.state.selected_layers.clear();
    assert!(s.apply_scene(p, preview).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
}

#[test]
fn reject_ambiguous_or_ineligible_targets_before_enable() {
    let mut s = fixture(180.);
    let id = s.state.selected_layers[0];
    s.state.selected_layers.push(id);
    assert!(s.scene_offer().is_err());
    s.state.selected_layers.pop();
    s.set_time(elapsed(3500));
    assert!(s.scene_offer().is_err());
    s.set_time(Tick::ZERO);
    let cid = s.active_comp_id().unwrap();
    let l = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layer_mut(id).unwrap();
    l.props.prop_mut("transform/anchor").unwrap().value = Value::Vec3([0.; 3]);
    assert!(s.scene_offer().is_err());
}
