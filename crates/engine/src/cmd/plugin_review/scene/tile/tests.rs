use super::super::{Command, Permission, Preview, Project, Session, Tick};
use super::*;
use craft_plugin_review::{
    field::pattern::Pattern,
    library::{Catalog, Host, Route},
    tool::Tool,
};
use effectcraft_render::{Backend, NoFootage, RenderOpts, Renderer, render_frame};
use serde_json::json;
use std::sync::Arc;

fn fixture() -> Session {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Texture","width":64,"height":32,"duration":3,"frameRate":30})).unwrap();
    s.execute("layer.newSolid", json!({"color":[1,0,0]})).unwrap();
    Arc::make_mut(&mut s.project).settings.bit_depth = effectcraft_project::BitDepth::Bpc32;
    s.state.selected_layers = vec![s.active_comp().unwrap().layers[0].id];
    let motion = Motion {
        pattern: Pattern {
            seed: 52,
            cells: [3, 5],
            detail: 0.5,
            threshold: 0.5,
            feather: 0.4,
            relief: 0.25,
            low_linear_srgba: [0., 0.1, 0.3, 0.25],
            high_linear_srgba: [1., 0.5, 0.2, 1.],
        },
        period: [32, 16],
        frames: 12,
        travel: [-1, 2],
    };
    let tool = Tool {
        schema: "craft.tool.1".into(),
        id: "studio.example.texture".into(),
        title: "Texture".into(),
        version: [1, 0, 0],
        command: Command::TileMotion(motion),
    };
    s.plugin_review_import(&tool.pack().unwrap()).unwrap();
    s
}

fn proposal(s: &Session) -> (Permission, Preview) {
    let p = s.enable_scene(&s.scene_offer().unwrap()).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let task = s
        .preview_scene(&p, move || {
            let _ = tx.send(());
        })
        .unwrap();
    rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
    (p, task.poll().unwrap().unwrap())
}

#[test]
fn private_loop_matches_reopened_export_and_phase_offsets_layer_time() {
    let mut s = fixture();
    let before = s.project.clone();
    let cid = s.active_comp_id().unwrap();
    let (p, v) = proposal(&s);
    assert!(Arc::ptr_eq(&before, &s.project));
    let images = [0, 6, 12].map(|i| v.wipe_image(i).unwrap().1.to_vec());
    assert_eq!(images[0], images[2]);
    assert_ne!(images[0], images[1]);
    s.apply_scene(p, v).unwrap();
    assert!(s.scene_offer().is_err());
    let mut saved = Project::from_json(&s.project.to_json()).unwrap();
    let rate = saved.comp(cid).unwrap().frame_rate;
    let mut export = Renderer::new(&saved, &NoFootage, RenderOpts { scale: 1., backend: Backend::Cpu, ..Default::default() });
    export.movie_export = true;
    for (frame, expected) in [0, 6, 12].into_iter().zip(images) {
        let time = rate.tick_of(frame);
        let img = render_frame(&saved, cid, time, 1.);
        assert_eq!(img.data, export.comp_frame(cid, time).data);
        assert_eq!(img.data.len() * 4, expected.len());
        for (pixel, rgba) in img.data.iter().zip(expected.chunks_exact(4)) {
            assert!((pixel[3] * 255. - f32::from(rgba[3])).abs() < 0.51);
            for channel in 0..3 {
                assert!((pixel[channel] * 255. - f32::from(rgba[channel]) * pixel[3]).abs() < 0.6);
            }
        }
    }
    let halfway = render_frame(&saved, cid, rate.tick_of(6), 1.);
    let fx = saved.comp_mut(cid).unwrap().layers[0].props.sub_mut("effects").unwrap().sub_mut(ID).unwrap();
    fx.get_mut("phase").unwrap().value = Value::Scalar(50.);
    assert_eq!(halfway.data, render_frame(&saved, cid, Tick::ZERO, 1.).data);
    assert!(s.undo());
    assert_eq!(before.comp(cid), s.active_comp());
}

#[test]
fn library_replacement_cancellation_and_conflicts_leave_the_solid_intact() {
    let mut s = fixture();
    assert!(s.execute("effect.apply", json!({"effect":ID})).is_err());
    let before = s.project.clone();
    let scene = s.scene_offer().unwrap();
    let Command::TileMotion(motion) = &scene.offer.tool.command else { panic!() };
    assert!(stage(&scene.target, motion, &|| true).is_err());
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("texture.craftplugin"), scene.offer.tool.pack().unwrap()).unwrap();
    let library = Catalog::scan(dir.path(), || false).unwrap();
    let entry = library.entries.first().unwrap();
    assert_eq!(entry.target(Host::EffectCraft).unwrap().route, Route::Tool);
    assert!(!s.plugin_review_entry(entry).unwrap().enabled);
    let (p, v) = proposal(&s);
    p.cancel();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    s.plugin_review_entry(entry).unwrap();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    s.state.selected_layers.clear();
    assert!(s.apply_scene(p, v).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
    s.state.selected_layers = vec![scene.target.layer];
    s.execute("mask.new", json!({"vertices":[[0,0],[20,0],[20,20]],"closed":true})).unwrap();
    assert!(s.scene_offer().is_err());
}

fn motion_text(s: &Session) -> &str {
    let fx = s.active_comp().unwrap().layers[0].effects().unwrap().sub(ID).unwrap();
    let Value::Str(text) = &fx.get("motion").unwrap().value else { panic!() };
    text
}

#[test]
fn reset_after_reopen_restores_phase_without_erasing_the_texture() {
    let mut s = fixture();
    let cid = s.active_comp_id().unwrap();
    let layer = s.state.selected_layers[0].0;
    let mut newer = s.scene_offer().unwrap().offer.tool;
    newer.version = [2, 0, 0];
    let Command::TileMotion(motion) = &mut newer.command else { panic!() };
    motion.pattern.seed += 1;
    let (p, v) = proposal(&s);
    s.apply_scene(p, v).unwrap();
    let recipe = motion_text(&s).to_owned();
    let original = render_frame(&s.project, cid, Tick::ZERO, 1.);
    s.execute("prop.set", json!({"layer":layer,"path":"effects/#1/phase","value":50})).unwrap();
    let shifted = render_frame(&s.project, cid, Tick::ZERO, 1.);
    assert_ne!(original.data, shifted.data);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("texture.ecproj");
    s.execute("file.saveAs", json!({"path":path})).unwrap();
    s.execute("file.closeProject", json!({})).unwrap();
    s.execute("file.open", json!({"path":path})).unwrap();
    assert!(s.plugin_review_status().is_none());
    assert_eq!(shifted.data, render_frame(&s.project, cid, Tick::ZERO, 1.).data);
    s.plugin_review_import(&newer.pack().unwrap()).unwrap();
    s.state.selected_layers = vec![s.active_comp().unwrap().layers[0].id];
    assert!(s.scene_offer().is_err());
    assert!(s.execute("prop.reset", json!({"layer":layer,"path":"effects/#1/motion","default":""})).is_err());
    s.execute("effect.reset", json!({"layer":layer,"effect":ID})).unwrap();
    assert_eq!(motion_text(&s), recipe);
    assert_eq!(original.data, render_frame(&s.project, cid, Tick::ZERO, 1.).data);
    assert!(s.undo());
    assert_eq!(shifted.data, render_frame(&s.project, cid, Tick::ZERO, 1.).data);
}

#[test]
fn future_texture_settings_pass_through_and_survive_reset_and_resave() {
    use super::super::saved::{Inventory, State};
    let mut s = fixture();
    let cid = s.active_comp_id().unwrap();
    let layer = s.state.selected_layers[0].0;
    let solid = render_frame(&s.project, cid, Tick::ZERO, 1.);
    let (p, v) = proposal(&s);
    s.apply_scene(p, v).unwrap();
    let mut future: serde_json::Value = serde_json::from_str(motion_text(&s)).unwrap();
    future["schema"] = json!(99);
    let text = future.to_string();
    let fx = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layers[0].props.sub_mut("effects").unwrap().sub_mut(ID).unwrap();
    fx.get_mut("motion").unwrap().value = Value::Str(text.clone());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("future.ecproj");
    s.execute("file.saveAs", json!({"path":path})).unwrap();
    for _ in 0..2 {
        s.execute("file.closeProject", json!({})).unwrap();
        s.execute("file.open", json!({"path":path})).unwrap();
        let inventory = Inventory::inspect(&s).unwrap();
        assert!(matches!(inventory.state(0, &s, None), State::Note(note) if note.contains("Unsupported")));
        assert!(inventory.rows()[0].identity.is_none());
        assert_eq!(motion_text(&s), text);
        assert!(s.execute("effect.warning", json!({"layer":layer,"effect":ID})).unwrap()["warning"].is_string());
        assert_eq!(solid.data, render_frame(&s.project, cid, Tick::ZERO, 1.).data);
        s.execute("effect.reset", json!({"layer":layer,"effect":ID})).unwrap();
        s.execute("file.save", json!({})).unwrap();
    }
}

#[test]
fn saved_inventory_does_not_validate_animated_recipe_from_static_value() {
    use super::super::saved::{Inventory, State};
    let mut s = fixture();
    let layer = s.state.selected_layers[0].0;
    let (p, v) = proposal(&s);
    s.apply_scene(p, v).unwrap();
    let recipe = motion_text(&s).to_owned();
    s.execute("prop.addKey", json!({"layer":layer, "path":"effects/#1/motion", "time":0, "value":"{}"})).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyed.ecproj");
    s.execute("file.saveAs", json!({"path":path})).unwrap();
    s.execute("file.closeProject", json!({})).unwrap();
    s.execute("file.open", json!({"path":path})).unwrap();
    assert_eq!(motion_text(&s), recipe);
    let inventory = Inventory::inspect(&s).unwrap();
    assert!(matches!(inventory.state(0, &s, None), State::Note(note) if note.contains("not checked")));
    assert!(s.execute("effect.warning", json!({"layer":layer,"effect":ID})).unwrap()["warning"].is_string());
}
