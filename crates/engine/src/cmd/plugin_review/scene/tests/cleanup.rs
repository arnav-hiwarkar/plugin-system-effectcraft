use super::*;
use crate::commands::plugin_review::cleanup::{Cleanup, Page};
use effectcraft_project::{Expression, Marker};

fn point(tick: i64) -> Marker {
    Marker { time: Tick(tick), comment: "Draft · private".into(), ..Default::default() }
}

fn session() -> Session {
    let mut s = fixture(Command::RemoveMarker { prefix: "Draft ·".into() });
    let id = s.active_comp_id().unwrap();
    let comp = Arc::make_mut(&mut s.project).comp_mut(id).unwrap();
    comp.layers[0].markers.push(point(2));
    comp.markers = vec![point(1), point(2), Marker { comment: "draft · private".into(), ..point(3) }];
    s.state.selected_layers.clear();
    s
}

fn preview(s: &Session) -> Cleanup {
    let mut review = s.cleanup_offer().unwrap();
    review.enable(s).unwrap();
    review.select(s, 1).unwrap();
    review
}

#[test]
fn choose_one_exact_point_and_persist_only_that_edit() {
    let mut s = session();
    let id = s.active_comp_id().unwrap();
    let before = s.project.clone();
    let steps = s.history.undo.len();
    assert!(s.inspection_offer().is_err() && s.scene_offer().is_err());
    let reply = s.execute("plugin.review.offer", json!({})).unwrap();
    assert_eq!(reply["enabled"], false);
    assert!(!reply.to_string().contains("private"));
    let mut review = s.cleanup_offer().unwrap();
    assert!(matches!(review.page(&s, 0).unwrap(), Page::Consent { prefix: "Draft ·", .. }));
    assert!(review.select(&s, 0).is_err());
    review.enable(&s).unwrap();
    assert!(matches!(review.page(&s, 0).unwrap(), Page::Browse { count: 2, number: 1, marker } if marker == &point(1)));
    assert!(review.select(&s, 2).is_err());
    assert!(review.confirm(&mut s).is_err());
    drop(preview(&s));
    let mut review = preview(&s);
    assert!(review.select(&s, 0).is_err());
    assert!(matches!(review.page(&s, 0).unwrap(), Page::Preview { number: 2, marker } if marker == &point(2)));
    assert!(Arc::ptr_eq(&before, &s.project));
    let mut expected = before.comp(id).unwrap().clone();
    expected.markers.remove(1);
    review.confirm(&mut s).unwrap();
    assert_eq!(s.history.undo.len(), steps + 1);
    assert_eq!(s.active_comp(), Some(&expected));
    assert_eq!(Project::from_json(&s.project.to_json()).unwrap().comp(id), Some(&expected));
    assert!(s.undo());
    assert_eq!(s.active_comp(), before.comp(id));
}

#[test]
fn metadata_ranges_and_oversize_comments_are_never_candidates() {
    let mut s = session();
    let id = s.active_comp_id().unwrap();
    let markers = &mut Arc::make_mut(&mut s.project).comp_mut(id).unwrap().markers;
    *markers = vec![
        Marker { protected: true, ..point(1) },
        Marker { chapter: "Part".into(), ..point(2) },
        Marker { url: "link".into(), ..point(3) },
        Marker { frame_target: "target".into(), ..point(4) },
        Marker { duration: Tick(1), ..point(5) },
        Marker { cue_point: Some(Default::default()), ..point(6) },
        Marker { comment: "Draft ·".repeat(100), ..point(7) },
        point(-1),
    ];
    assert!(s.cleanup_offer().unwrap().enable(&s).is_err());
    let markers = &mut Arc::make_mut(&mut s.project).comp_mut(id).unwrap().markers;
    markers.resize(craft_plugin_review::inspection::MAX_ITEMS + 1, point(8));
    assert!(s.cleanup_offer().unwrap().enable(&s).is_err());
}

#[test]
fn expressions_in_another_comp_and_parent_layers_block_cleanup() {
    for nested in [false, true] {
        let mut s = session();
        let id = s.active_comp_id().unwrap();
        s.execute("comp.new", json!({"name":"Other","width":128,"height":128,"duration":3,"frameRate":30})).unwrap();
        if nested {
            s.execute("layer.addItem", json!({"item":id.0})).unwrap();
        } else {
            s.execute("layer.newSolid", json!({"width":12,"height":10})).unwrap();
            let other = s.active_comp_id().unwrap();
            let layer = &mut Arc::make_mut(&mut s.project).comp_mut(other).unwrap().layers[0];
            layer.props.prop_mut("transform/position").unwrap().expr = Some(Expression { text: r#"comp("Stage").marker.key(1).time"#.into(), enabled: false });
        }
        s.state.active_comp = Some(id);
        s.state.selected_layers.clear();
        assert!(s.cleanup_offer().unwrap().enable(&s).is_err());
    }
}

#[test]
fn changed_target_source_or_automation_retires_confirmation() {
    for case in ["protected", "reimport", "selection", "gate", "file", "undo", "playhead"] {
        let mut s = session();
        s.state.project_selection.clear();
        let bytes = s.plugin_review.tool_offer(Host::EffectCraft).unwrap().tool.pack().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cleanup.craftplugin");
        std::fs::write(&path, &bytes).unwrap();
        s.plugin_review_import_file(&path).unwrap();
        let review = preview(&s);
        let id = s.active_comp_id().unwrap();
        match case {
            "protected" => Arc::make_mut(&mut s.project).comp_mut(id).unwrap().markers[1].protected = true,
            "reimport" => {
                s.plugin_review_import_file(&path).unwrap();
            }
            "selection" => {
                s.execute("project.select", json!({"items":[id.0]})).unwrap();
                s.execute("project.select", json!({"items":[]})).unwrap();
            }
            "gate" => s.command_gate = Some(Arc::new(|_, _, _| Ok(()))),
            "file" => std::fs::write(&path, b"replacement").unwrap(),
            "undo" => {
                s.execute("layer.newSolid", json!({"width":12,"height":10})).unwrap();
                assert!(s.undo());
            }
            "playhead" => {
                s.set_time(Tick::from_seconds_f64(1.));
                s.set_time(Tick::ZERO);
            }
            _ => unreachable!(),
        }
        let before = s.project.clone();
        let steps = s.history.undo.len();
        assert!(review.confirm(&mut s).is_err(), "{case}");
        assert!(Arc::ptr_eq(&before, &s.project));
        assert_eq!(s.history.undo.len(), steps);
    }
}
