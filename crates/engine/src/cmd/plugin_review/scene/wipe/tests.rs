use super::super::{Command, Permission, Preview, Session};
use super::*;
use craft_plugin_review::tool::Tool;
use serde_json::json;
use std::sync::Arc;

fn fixture(w: Wipe) -> Session {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Pair","width":288,"height":162,"duration":3,"frameRate":30})).unwrap();
    for color in [[0, 0, 1], [1, 0, 0]] {
        s.execute("layer.newSolid", json!({"color":color})).unwrap();
    }
    let cid = s.active_comp_id().unwrap();
    let project = Arc::make_mut(&mut s.project);
    project.settings.bit_depth = effectcraft_project::BitDepth::Bpc32;
    let c = project.comp_mut(cid).unwrap();
    let rate = c.frame_rate;
    c.layers[0].start_time = rate.tick_of(2);
    c.layers[0].in_point = rate.tick_of(2);
    c.layers[0].out_point = rate.tick_of(15);
    c.layers[1].in_point = rate.tick_of(6);
    s.state.selected_layers = vec![c.layers[1].id, c.layers[0].id];
    let tool = Tool { schema: "craft.tool.1".into(), id: "studio.example.wipe".into(), title: "Wipe".into(), version: [1, 0, 0], command: Command::Wipe(w) };
    s.plugin_review_import(&tool.pack().unwrap()).unwrap();
    s
}

fn proposal(s: &Session) -> (Permission, Preview) {
    let scene = s.scene_offer().unwrap();
    let Command::Wipe(w) = scene.offer.tool.command else { panic!() };
    let p = s.enable_scene(&scene).unwrap();
    let ticket = p.grant.begin(&s.plugin_review, &scene.target).unwrap();
    let Staged { project, frames, images, summary } = stage(&scene.target, w, &|| ticket.is_cancelled()).unwrap();
    (p, Preview { ticket, project, frames, images, summary, output: None })
}

#[test]
fn reopened_native_frames_match_sdk_preview_and_one_undo_restores_stack() {
    for (slant, reverse, softness) in [(0.375, true, 0.23), (-0.6, false, 0.4), (0., true, 0.000001)] {
        let mut s = fixture(Wipe { slant, reverse, softness });
        let before = s.project.clone();
        let cid = s.active_comp_id().unwrap();
        let (p, v) = proposal(&s);
        assert!(Arc::ptr_eq(&before, &s.project));
        assert_eq!(v.frames().len(), 9);
        let samples: Vec<_> = (0..9).map(|i| v.wipe_image(i).unwrap().1.to_vec()).collect();
        assert_ne!(samples[0], samples[8]);
        s.apply_scene(p, v).unwrap();
        let saved = Project::from_json(&s.project.to_json()).unwrap();
        let comp = saved.comp(cid).unwrap();
        assert_eq!(comp.layers[1], before.comp(cid).unwrap().layers[1]);
        let fx = comp.layers[0].effects().unwrap().sub(ID).unwrap();
        let keys = &fx.get("progress").unwrap().keys;
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].time, comp.frame_rate.tick_of(4));
        assert_eq!(keys[1].time, comp.frame_rate.tick_of(12));
        for (i, sample) in samples.iter().enumerate() {
            let img = effectcraft_render::render_frame(&saved, cid, comp.frame_rate.tick_of(6 + i as i64), 1.);
            assert_eq!(img.data.len() * 4, sample.len());
            for (pixel, expected) in img.data.iter().zip(sample.chunks_exact(4)) {
                for (&v, &byte) in pixel.iter().zip(expected) {
                    assert!((v * 255. - f32::from(byte)).abs() < 0.51);
                }
            }
        }
        assert!(s.undo());
        assert_eq!(before.comp(cid), s.active_comp());
    }
}

#[test]
fn stale_selection_cancel_and_interrupted_work_never_apply() {
    let w = Wipe { slant: 0.2, reverse: true, softness: 0.1 };
    let mut s = fixture(w);
    let before = s.project.clone();
    let target = s.scene_target().unwrap();
    let checks = std::cell::Cell::new(0);
    assert!(
        stage(&target, w, &|| {
            checks.set(checks.get() + 1);
            checks.get() > 10
        })
        .is_err()
    );
    assert!(checks.get() > 10);
    let (p, v) = proposal(&s);
    p.cancel();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    s.state.selected_layers.pop();
    assert!(s.apply_scene(p, v).is_err());
    assert!(s.scene_offer().is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
}

#[test]
fn rejects_third_input_transparency_links_and_short_overlap() {
    let mut s = fixture(Wipe { slant: 0., reverse: false, softness: 1. });
    let cid = s.active_comp_id().unwrap();
    let before = s.project.clone();
    assert!(s.scene_offer().is_ok());
    for i in 0..5 {
        s.project = before.clone();
        let c = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap();
        let id = c.layers[0].id;
        match i {
            0 => {
                let extra = c.layers[1].clone();
                c.layers.push(extra);
            }
            1 => c.layers[0].props.prop_mut("transform/opacity").unwrap().value = Value::Scalar(90.),
            2 => c.layers[1].parent = Some(id),
            3 => c.layers[0].out_point = c.frame_rate.tick_of(8),
            _ => c.layers[1].switches.guide = true,
        }
        assert!(s.scene_offer().is_err());
    }
}

#[test]
fn library_tool_requires_consent_and_reimport_invalidates_preview() {
    use craft_plugin_review::library::{Catalog, Host, Route};
    assert!(effectcraft_effects::needs_consent(ID));
    assert!(effectcraft_effects::consent_only(ID).is_some());
    let mut s = fixture(Wipe { slant: 0., reverse: false, softness: 0.25 });
    let before = s.project.clone();
    let bytes = s.scene_offer().unwrap().offer.tool.pack().unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("wipe.craftplugin"), bytes).unwrap();
    let library = Catalog::scan(dir.path(), || false).unwrap();
    let entry = library.entries.first().unwrap();
    assert!(matches!(entry.target(Host::EffectCraft).unwrap().route, Route::Tool));
    assert!(!s.plugin_review_entry(entry).unwrap().enabled);
    let (permission, preview) = proposal(&s);
    assert!(!s.plugin_review_entry(entry).unwrap().enabled);
    assert!(s.apply_scene(permission, preview).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
}
