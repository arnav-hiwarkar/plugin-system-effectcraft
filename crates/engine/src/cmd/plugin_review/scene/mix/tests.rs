use super::super::{Command, Permission, Preview, Project, Session};
use super::*;
use craft_plugin_review::{
    library::{Catalog, Host, Route},
    tool::Tool,
};
use serde_json::json;
use std::sync::Arc;

fn fixture(mode: Mode) -> Session {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Pair","width":48,"height":32,"duration":3,"frameRate":30})).unwrap();
    for color in [[0., 0., 1.], [1., 0., 0.]] {
        s.execute("layer.newSolid", json!({"color":color})).unwrap();
    }
    let cid = s.active_comp_id().unwrap();
    let p = Arc::make_mut(&mut s.project);
    p.settings.bit_depth = BitDepth::Bpc32;
    p.settings.working_space = Some(ColorSpace::Srgb);
    p.settings.linearize = true;
    let c = p.comp_mut(cid).unwrap();
    s.state.selected_layers = vec![c.layers[1].id, c.layers[0].id];
    for (i, color, opacity) in [(0, [1.25, 0.37, 0.72], 80.), (1, [0.82, 0.58, 0.19], 65.)] {
        let l = &mut p.comp_mut(cid).unwrap().layers[i];
        l.props.prop_mut("transform/opacity").unwrap().value = Value::Scalar(opacity);
        let id = l.source.item().unwrap();
        let ItemKind::Solid(solid) = &mut p.item_mut(id).unwrap().kind else { panic!() };
        solid.color = color;
    }
    let tool = Tool {
        schema: "craft.tool.1".into(),
        id: "studio.example.mix".into(),
        title: "Blend".into(),
        version: [1, 0, 0],
        command: Command::Mix(Mix { mode, strength: 0.625 }),
    };
    s.plugin_review_import(&tool.pack().unwrap()).unwrap();
    s
}

fn proposal(s: &Session) -> (Permission, Preview) {
    let scene = s.scene_offer().unwrap();
    let Command::Mix(mix) = scene.offer.tool.command else { panic!() };
    let p = s.enable_scene(&scene).unwrap();
    let ticket = p.grant.begin(&s.plugin_review, &scene.target).unwrap();
    let wipe::Staged { project, frames, images, summary } = stage(&scene.target, mix, &|| ticket.is_cancelled()).unwrap();
    (p, Preview { filter_files: Default::default(), ticket, project, frames, images, summary, output: None })
}

#[test]
fn saved_native_stack_matches_uniform_preview_with_partial_alpha_and_hdr() {
    for mode in [Mode::SourceOver, Mode::Multiply, Mode::Screen, Mode::Overlay, Mode::Difference, Mode::Darken, Mode::Lighten, Mode::Add] {
        let mut s = fixture(mode);
        let cid = s.active_comp_id().unwrap();
        let before = s.project.clone();
        let (p, v) = proposal(&s);
        assert!(Arc::ptr_eq(&s.project, &before));
        let sample = v.wipe_image(0).unwrap().1[..4].to_vec();
        s.apply_scene(p, v).unwrap();
        let saved = Project::from_json(&s.project.to_json()).unwrap();
        let mut expected = before.comp(cid).unwrap().clone();
        expected.layers[0].blend_mode = native(mode);
        expected.layers[0].props.prop_mut("transform/opacity").unwrap().value = Value::Scalar(50.);
        assert_eq!(saved.comp(cid), Some(&expected));
        let frame = effectcraft_render::render_frame(&saved, cid, Tick::ZERO, 1.);
        assert_eq!(frame.data.len(), 48 * 32);
        for &[r, g, b, a] in &frame.data {
            assert!((a - 0.825).abs() < 1e-5);
            if mode == Mode::Add {
                assert!(r / a > 1.);
            }
            for (v, &byte) in [r / a, g / a, b / a, a].into_iter().zip(&sample) {
                assert!((v.clamp(0., 1.) * 255. - f32::from(byte)).abs() < 0.51, "{mode:?}");
            }
        }
        assert!(s.undo());
        assert_eq!(s.active_comp(), before.comp(cid));
    }
}

#[test]
fn rejects_ambiguous_inputs_non_linear_blending_and_hidden_layers() {
    let mut s = fixture(Mode::Overlay);
    let before = s.project.clone();
    let cid = s.active_comp_id().unwrap();
    assert!(s.scene_offer().is_ok());
    for case in 0..8 {
        s.project = before.clone();
        let p = Arc::make_mut(&mut s.project);
        let c = p.comp_mut(cid).unwrap();
        match case {
            0 => {
                let mut hidden = c.layers[1].clone();
                hidden.id = effectcraft_project::LayerId(999);
                hidden.switches.video = false;
                c.layers.push(hidden);
            }
            1 => c.layers[0].switches.locked = true,
            2 => c.layers[1].blend_mode = BlendMode::Multiply,
            3 => c.layers[1].out_point = c.frame_rate.tick_of(2),
            4 => c.layers[0].props.prop_mut("transform/opacity").unwrap().keys.push(super::super::Keyframe::new(Tick::ZERO, Value::Scalar(30.))),
            5 => p.settings.linearize = false,
            6 => p.settings.bit_depth = BitDepth::Bpc8,
            _ => p.settings.hdr = HdrMode::ToneMap,
        }
        assert!(s.scene_offer().is_err(), "{case}");
    }
    s.project = before;
    s.state.selected_layers[1] = s.state.selected_layers[0];
    assert!(s.scene_offer().is_err());
}

#[test]
fn library_reimport_cancellation_and_selection_changes_invalidate_the_grant() {
    let mut s = fixture(Mode::Screen);
    let before = s.project.clone();
    let scene = s.scene_offer().unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("mix.craftplugin"), scene.offer.tool.pack().unwrap()).unwrap();
    let library = Catalog::scan(dir.path(), || false).unwrap();
    let entry = library.entries.first().unwrap();
    let target = entry.target(Host::EffectCraft).unwrap();
    assert!(target.refusal.is_none() && matches!(target.route, Route::Tool));
    assert!(!s.plugin_review_entry(entry).unwrap().enabled);
    let (p, v) = proposal(&s);
    s.plugin_review_entry(entry).unwrap();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    p.cancel();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    s.state.selected_layers.reverse();
    assert!(s.apply_scene(p, v).is_err());
    let polls = std::cell::Cell::new(0);
    let Command::Mix(mix) = scene.offer.tool.command else { panic!() };
    assert!(
        stage(&scene.target, mix, &|| {
            polls.set(polls.get() + 1);
            polls.get() == 2
        })
        .is_err()
    );
    assert_eq!(polls.get(), 2);
    assert!(Arc::ptr_eq(&s.project, &before));
}

#[test]
fn refuses_native_screen_when_float_cancellation_loses_white() {
    let mut s = fixture(Mode::Screen);
    let cid = s.active_comp_id().unwrap();
    let project = Arc::make_mut(&mut s.project);
    for (i, color) in [(0, [1.; 3]), (1, [100_000.; 3])] {
        let layer = &mut project.comp_mut(cid).unwrap().layers[i];
        layer.props.prop_mut("transform/opacity").unwrap().value = Value::Scalar(100.);
        let id = layer.source.item().unwrap();
        let ItemKind::Solid(solid) = &mut project.item_mut(id).unwrap().kind else { panic!() };
        solid.color = color;
    }
    let before = s.project.clone();
    let target = s.scene_target().unwrap();
    // The SDK factors Screen to retain white. Native cb + 1 - cb rounds to zero.
    let mix = Mix { mode: Mode::Screen, strength: 1. };
    assert!(matches!(stage(&target,mix,&||false),Err(reason) if reason.contains("Native blending")));
    assert!(Arc::ptr_eq(&s.project, &before));
}

#[test]
fn applying_a_stale_preview_cannot_replace_a_newer_project() {
    let mut s = fixture(Mode::Multiply);
    let (p, v) = proposal(&s);
    let cid = s.active_comp_id().unwrap();
    Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layers[1].name = "Revised backdrop".into();
    let newer = s.project.clone();
    assert!(s.apply_scene(p, v).is_err());
    assert!(Arc::ptr_eq(&newer, &s.project));
}
