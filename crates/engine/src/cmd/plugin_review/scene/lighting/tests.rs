use super::super::{Permission, Preview, Session};
use super::*;
use craft_plugin_review::{
    library::{Catalog, Host, Route},
    tool::Tool,
};
use serde_json::json;
use std::sync::Arc;

fn fixture() -> Session {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Stage","width":128,"height":96,"duration":3,"frameRate":30})).unwrap();
    let id = s.execute("layer.newPrimitive", json!({"kind":"sphere","radius":30,"metallic":15})).unwrap()["layer"].as_u64().unwrap();
    s.state.selected_layers = vec![effectcraft_project::LayerId(id)];
    let tool = Tool {
        schema: "craft.tool.1".into(),
        id: "studio.example.lighting".into(),
        title: "Lighting".into(),
        version: [1, 0, 0],
        command: Command::Lighting { key: 95., fill: 30., rim: 140., tint: [0.75, 0.25, 0.125], gloss: 70. },
    };
    s.plugin_review_import(&tool.pack().unwrap()).unwrap();
    s
}

fn preview(s: &Session) -> (Permission, Preview) {
    let scene = s.scene_offer().unwrap();
    let p = s.enable_scene(&scene).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let job = s
        .preview_scene(&p, move || {
            let _ = tx.send(());
        })
        .unwrap();
    rx.recv().unwrap();
    (p, job.poll().unwrap().unwrap())
}

#[test]
fn saved_lights_and_instance_material_reproduce_the_reviewed_frame_and_undo_together() {
    let mut s = fixture();
    let cid = s.active_comp_id().unwrap();
    let before = s.project.clone();
    let (p, v) = preview(&s);
    assert!(Arc::ptr_eq(&s.project, &before));
    let after = v.wipe_image(1).unwrap().1.to_vec();
    assert_ne!(v.wipe_image(0).unwrap().1, after.as_slice());
    s.apply_scene(p, v).unwrap();
    s.plugin_review_clear();
    let saved = Project::from_json(&s.project.to_file_json().unwrap()).unwrap();
    let mut expected = before.comp(cid).unwrap().layers[0].clone();
    expected.props.prop_mut("materialOptions/baseColor").unwrap().value = Value::Color([0.75, 0.25, 0.125, 1.]);
    expected.props.prop_mut("materialOptions/roughness").unwrap().value = Value::Scalar(30.);
    let layers = &saved.comp(cid).unwrap().layers;
    assert_eq!(layers[0], expected);
    assert_eq!(layers.len(), 4);
    for (light, intensity) in layers.iter().skip(1).zip([95., 30., 140.]) {
        assert_eq!(light.source, LayerSource::Light { kind: LightKind::Point });
        assert_eq!(light.props.prop("lightOptions/intensity").unwrap().value, Value::Scalar(intensity));
        assert_eq!((light.in_point, light.out_point), (expected.in_point, expected.out_point));
    }
    assert_eq!(image(&saved, &s.scene_target().unwrap(), &|| false).unwrap().rgba, after);
    assert!(s.undo());
    assert_eq!(s.active_comp(), before.comp(cid));
}

#[test]
fn only_the_explicit_static_instance_can_receive_the_rig() {
    let mut s = fixture();
    let cid = s.active_comp_id().unwrap();
    let before = s.project.clone();
    assert!(s.scene_offer().is_ok());
    for case in 0..6 {
        s.project = before.clone();
        let c = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap();
        let l = &mut c.layers[0];
        match case {
            0 => l.switches.locked = true,
            1 => l.props.prop_mut("materialOptions/acceptsLights").unwrap().value = Value::Bool(false),
            2 => l.props.prop_mut("materialOptions/roughness").unwrap().keys.push(effectcraft_project::Keyframe::new(Tick::ZERO, Value::Scalar(20.))),
            3 => c.renderer = Renderer::Classic3D,
            4 => l.source = LayerSource::Null,
            _ => {
                s.execute("layer.newPrimitive", json!({"kind":"cube"})).unwrap();
            }
        }
        assert!(s.scene_offer().is_err(), "{case}");
    }
    s.project = before;
    s.state.selected_layers.clear();
    assert!(s.scene_offer().is_err());
}

#[test]
fn library_reimport_cancel_and_stale_geometry_discard_staged_lights() {
    let mut s = fixture();
    let scene = s.scene_offer().unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("light.craftplugin"), scene.offer.tool.pack().unwrap()).unwrap();
    let catalog = Catalog::scan(dir.path(), || false).unwrap();
    let entry = &catalog.entries[0];
    let target = entry.target(Host::EffectCraft).unwrap();
    assert!(target.refusal.is_none() && matches!(target.route, Route::Tool));
    assert!(!s.plugin_review_entry(entry).unwrap().enabled);
    let before = s.project.clone();
    let (p, v) = preview(&s);
    s.plugin_review_entry(entry).unwrap();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = preview(&s);
    p.cancel();
    assert!(s.apply_scene(p, v).is_err());
    let polls = std::cell::Cell::new(0);
    assert!(
        stage(&scene.target, &scene.offer.tool.command, &|| {
            polls.set(polls.get() + 1);
            polls.get() >= 3
        })
        .is_err()
    );
    assert!(polls.get() >= 3);
    assert!(Arc::ptr_eq(&before, &s.project));
    let (p, v) = preview(&s);
    let cid = s.active_comp_id().unwrap();
    Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layers[0].props.prop_mut("geometryOptions/radius").unwrap().value = Value::Scalar(12.);
    let changed = s.project.clone();
    assert!(s.apply_scene(p, v).is_err());
    assert!(Arc::ptr_eq(&changed, &s.project));
}
