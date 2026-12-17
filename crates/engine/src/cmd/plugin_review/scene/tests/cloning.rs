use super::*;
use crate::KeyRef;
use craft_plugin_review::library::{Catalog, Host, Route};
use effectcraft_keyframe::{Ease, Interp};

fn selected(offset_frames: i32) -> Session {
    let mut s = fixture(Command::CloneKeys { offset_frames });
    s.state.selected_layers.truncate(2);
    let cid = s.active_comp_id().unwrap();
    let c = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap();
    for (i, name) in ["position", "scale", "opacity"].into_iter().enumerate() {
        let layer = s.state.selected_layers[i % 2];
        let time = c.frame_rate.tick_of(10 + i as i64) + Tick(6);
        let p = c.layer_mut(layer).unwrap().transform_mut().unwrap().get_mut(name).unwrap();
        let mut key = Keyframe::new(time, p.value.clone()).eased();
        key.label = 4;
        key.continuous = true;
        key.muted = i == 2;
        key.out_interp = Interp::Hold;
        if i == 0 {
            key.spatial_in = [-2., 3., 4.];
            key.spatial_out = [5., -6., 7.];
            key.spatial_auto = false;
            key.spatial_continuous = true;
            key.in_ease = vec![Ease::EASY];
            key.out_ease = vec![Ease::EASY];
        } else if i == 1 {
            key.in_ease[1] = Ease { speed: -8., influence: 0.75 };
        }
        p.keys.push(key);
        s.state.selected_keys.push(KeyRef { layer, prop: p.uid, time });
    }
    s
}

#[test]
fn signed_copies_preserve_complete_keys_selection_save_and_one_undo() {
    for offset in [-5, 7] {
        let mut s = selected(offset);
        let cid = s.active_comp_id().unwrap();
        let before = s.project.clone();
        let selected = s.state.selected_keys.clone();
        let mut expected = before.comp(cid).unwrap().clone();
        let delta = expected.frame_rate.tick_of(i64::from(offset));
        for k in &selected {
            let p = expected.layer_mut(k.layer).unwrap().props.find_mut(k.prop).unwrap();
            let mut copy = p.keys[0].clone();
            copy.time = k.time + delta;
            p.keys.push(copy);
            p.keys.sort_by_key(|a| a.time);
        }
        let steps = s.history.undo.len();
        let (p, v) = proposal(&s);
        assert!(p.scene.description.contains(&format!("destinations {}–{}f", 10 + offset, 12 + offset)));
        assert_eq!(v.frames().len(), 3);
        assert_eq!(v.project.comp(cid), Some(&expected));
        assert!(Arc::ptr_eq(&before, &s.project));
        s.apply_scene(p, v).unwrap();
        assert_eq!(s.state.selected_keys, selected);
        assert_eq!(s.history.undo.len(), steps + 1);
        assert_eq!(s.active_comp(), Some(&expected));
        assert_eq!(Project::from_json(&s.project.to_json()).unwrap().comp(cid), Some(&expected));
        assert!(s.undo());
        assert_eq!(s.active_comp(), before.comp(cid));
    }
}

#[test]
fn clone_rejects_whole_batch_on_bad_last_track_or_destination() {
    for case in ["locked", "occupied", "unsupported", "roving", "missing", "duplicate", "wrong layer", "outside"] {
        let mut s = selected(5);
        let cid = s.active_comp_id().unwrap();
        let k = s.state.selected_keys[2];
        let c = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap();
        let delta = c.frame_rate.tick_of(5);
        let l = c.layer_mut(k.layer).unwrap();
        match case {
            "locked" => l.switches.locked = true,
            "occupied" => l.props.find_mut(k.prop).unwrap().keys.push(Keyframe::new(k.time + delta, Value::Scalar(20.))),
            "unsupported" => {
                let anchor = l.transform_mut().unwrap().get_mut("anchor").unwrap();
                anchor.keys.push(Keyframe::new(k.time, anchor.value.clone()));
                s.state.selected_keys[2].prop = anchor.uid;
            }
            "roving" => l.props.find_mut(k.prop).unwrap().keys[0].roving = true,
            "missing" => s.state.selected_keys[2].time = Tick(1),
            "duplicate" => s.state.selected_keys.push(k),
            "wrong layer" => s.state.selected_layers.truncate(1),
            _ => l.out_point = k.time + delta,
        }
        let before = s.project.clone();
        let steps = s.history.undo.len();
        assert!(s.scene_offer().is_err(), "{case}");
        assert!(Arc::ptr_eq(&s.project, &before));
        assert_eq!(steps, s.history.undo.len());
    }
    assert!(selected(-11).scene_offer().is_err());
    assert!(selected(78).scene_offer().is_err());
}

#[test]
fn clone_library_review_rejects_key_round_trip_cancel_and_reimport() {
    let mut s = selected(5);
    let before = s.project.clone();
    let scene = s.scene_offer().unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("clone.craftplugin"), scene.offer.tool.pack().unwrap()).unwrap();
    let library = Catalog::scan(dir.path(), || false).unwrap();
    let entry = library.entries.first().unwrap();
    let target = entry.target(Host::EffectCraft).unwrap();
    assert!(target.refusal.is_none() && matches!(target.route, Route::Tool));
    assert!(!s.plugin_review_entry(entry).unwrap().enabled);
    let (p, v) = proposal(&s);
    let original = s.state.selected_keys.clone();
    let keys = original.iter().map(|k| json!({"layer": k.layer.0, "prop": k.prop, "time": 0})).collect::<Vec<_>>();
    s.execute("keys.select", json!({"keys": &keys[..1]})).unwrap();
    s.execute("keys.select", json!({"keys": keys})).unwrap();
    assert_eq!(s.state.selected_keys, original);
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    p.cancel();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    s.plugin_review_entry(entry).unwrap();
    assert!(s.apply_scene(p, v).is_err());
    let polls = std::cell::Cell::new(0);
    assert!(
        clone_keys::stage(&scene.target, 5, &|| {
            polls.set(polls.get() + 1);
            polls.get() == 5
        })
        .is_err()
    );
    assert_eq!(polls.get(), 5);
    assert!(Arc::ptr_eq(&before, &s.project));
}

#[test]
fn clone_offsets_use_composition_frames_on_stretched_tracks() {
    let mut s = selected(6);
    let cid = s.active_comp_id().unwrap();
    let k = s.state.selected_keys[0];
    let c = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap();
    let rate = c.frame_rate;
    c.layer_mut(k.layer).unwrap().stretch = 200.;
    let scene = s.scene_offer().unwrap();
    for invalid in [i32::MIN, -3601, 0, 3601, i32::MAX] {
        assert!(clone_keys::describe(&scene.target, invalid).is_err());
    }
    let (p, v) = proposal(&s);
    s.apply_scene(p, v).unwrap();
    let layer = s.active_comp().unwrap().layer(k.layer).unwrap();
    let keys = &layer.props.find(k.prop).unwrap().keys;
    assert_eq!(keys[1].time - keys[0].time, rate.tick_of(3));
    assert_eq!(layer.comp_time(keys[1].time) - layer.comp_time(keys[0].time), rate.tick_of(6));
}

#[test]
fn clone_never_overwrites_another_selected_source() {
    let mut s = selected(5);
    let cid = s.active_comp_id().unwrap();
    let k = s.state.selected_keys[0];
    let c = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap();
    let time = k.time + c.frame_rate.tick_of(5);
    let p = c.layer_mut(k.layer).unwrap().props.find_mut(k.prop).unwrap();
    p.keys.push(Keyframe::new(time, p.value.clone()));
    s.state.selected_keys.push(KeyRef { time, ..k });
    assert!(s.scene_offer().is_err());
    s.state.selected_keys.remove(0);
    let (permission, preview) = proposal(&s);
    s.apply_scene(permission, preview).unwrap();
    let p = s.active_comp().unwrap().layer(k.layer).unwrap().props.find(k.prop).unwrap();
    assert_eq!(p.keys.len(), 3);
    assert_eq!(p.keys[0].time, k.time);
    assert_eq!(p.keys[1].time, time);
}
