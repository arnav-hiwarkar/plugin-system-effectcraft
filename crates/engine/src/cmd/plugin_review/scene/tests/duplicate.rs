use super::*;
use effectcraft_project::{Expression, Footage, ItemId, MatteKind, TrackMatte, build::Ids, tracking};

fn nested() -> (Session, ItemId, ItemId) {
    let mut s = fixture(Command::Duplicate { depth: 1 });
    let child = s.active_comp_id().unwrap();
    s.execute("comp.new", json!({"name":"Main","width":128,"height":128,"duration":3,"frameRate":30})).unwrap();
    let root = s.active_comp_id().unwrap();
    for _ in 0..2 {
        s.execute("layer.addItem", json!({"item":child.0})).unwrap();
    }
    s.state.selected_layers.clear();
    let project = Arc::make_mut(&mut s.project);
    let label = project.item(child).unwrap().label;
    project.add_item("Main 2", label, None, ItemKind::Folder);
    let media = project.add_item("Plate", label, None, ItemKind::Footage(Footage { width: 128, height: 128, has_video: true, ..Default::default() }));
    let comp = project.comp(child).unwrap();
    let (a, b) = (comp.layers[0].id, comp.layers[1].id);
    let mut ids = Ids(&mut project.next_id);
    let mut control = ids.prop("pick", "Pick", Value::Layer(Some(a.0)));
    control.keys.push(Keyframe::new(Tick::ZERO, Value::Layer(Some(b.0))));
    control.keys.push(Keyframe::new(Tick(1), Value::Layer(Some(effectcraft_project::NO_LAYER))));
    let mut settings = tracking::TrackerSettings::new(tracking::TrackKind::Transform);
    settings.target = Some(b);
    let tracker = tracking::tracker(&mut ids, "Tracker", settings, &[]);
    let layers = &mut project.comp_mut(child).unwrap().layers;
    layers[1].source = layers[0].source.clone();
    layers[2].parent = Some(a);
    layers[2].track_matte = Some(TrackMatte { layer: b, kind: MatteKind::Alpha });
    layers[2].props.children.push(control.into());
    layers[2].props.children.push(tracker.into());
    layers[3].source = LayerSource::Footage { item: media };
    (s, root, child)
}

#[test]
fn library_preview_copies_shared_dependencies_once_and_reopens_without_the_package() {
    let (mut s, root, child) = nested();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("copy.craftplugin"), s.scene_offer().unwrap().offer.tool.pack().unwrap()).unwrap();
    let catalog = craft_plugin_review::library::Catalog::scan(dir.path(), || false).unwrap();
    assert!(!s.plugin_review_entry(&catalog.entries[0]).unwrap().enabled);
    let before = s.project.clone();
    let scene = s.scene_offer().unwrap();
    let p = s.enable_scene(&scene).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let job = s
        .preview_scene(&p, move || {
            let _ = tx.send(());
        })
        .unwrap();
    rx.recv().unwrap();
    let preview = job.poll().unwrap().unwrap();
    assert!(Arc::ptr_eq(&before, &s.project));
    assert!(preview.summary.contains("Main 3") && preview.summary.contains("Share Image") && preview.summary.contains("Plate"));
    s.apply_scene(p, preview).unwrap();
    s.plugin_review_clear();
    for (id, item) in &before.items {
        assert_eq!(s.project.item(*id), Some(item));
    }
    let reopened = Project::from_json(&s.project.to_file_json().unwrap()).unwrap();
    assert_eq!(reopened.comps().count(), 4);
    let copy = reopened.find_by_name("Main 3").unwrap().id;
    assert_ne!(copy, root);
    let outer = &reopened.comp(copy).unwrap().layers;
    let nested = outer[0].source.item().unwrap();
    assert_ne!(nested, child);
    assert_eq!(outer[1].source.item(), Some(nested));
    let layers = &reopened.comp(nested).unwrap().layers;
    let source = &before.comp(child).unwrap().layers;
    assert_ne!(layers[0].source, source[0].source);
    assert_eq!(layers[0].source, layers[1].source);
    assert_eq!(layers[3].source, source[3].source);
    for layer in layers {
        assert!(layer.id.0 >= before.next_id && layer.props.uid >= before.next_id);
        layer.props.walk("", &mut |_, prop| assert!(prop.uid >= before.next_id));
    }
    let (a, b) = (layers[0].id, layers[1].id);
    assert_eq!(layers[2].parent, Some(a));
    assert_eq!(layers[2].track_matte.unwrap().layer, b);
    assert_eq!(layers[2].props.group("tracker").unwrap().tracker_settings().unwrap().target, Some(b));
    let pick = layers[2].props.prop("pick").unwrap();
    assert_eq!(pick.value, Value::Layer(Some(a.0)));
    assert_eq!(pick.keys[0].value, Value::Layer(Some(b.0)));
    assert_eq!(pick.keys[1].value, Value::Layer(Some(effectcraft_project::NO_LAYER)));
    assert!(s.undo());
    assert!(s.project.same_content(&before));
}

#[test]
fn cancellation_and_replacing_even_an_identical_project_retire_the_copy() {
    let (mut s, _, _) = nested();
    let before = s.project.clone();
    let (p, preview) = proposal(&s);
    p.cancel();
    assert!(s.apply_scene(p, preview).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
    let (p, preview) = proposal(&s);
    s.project = Arc::new((*before).clone());
    assert!(s.apply_scene(p, preview).is_err());
    assert!(s.project.same_content(&before));
}

#[test]
fn invalid_graphs_and_interrupted_traversal_never_edit_the_original() {
    for case in 0..7 {
        let (mut s, root, child) = nested();
        let project = Arc::make_mut(&mut s.project);
        let layers = &mut project.comp_mut(child).unwrap().layers;
        match case {
            0 => layers[0].source = LayerSource::Comp { item: root },
            1 => layers[0].source = LayerSource::Comp { item: ItemId(u64::MAX) },
            2 => layers[0].parent = Some(layers[2].id),
            3 => layers[0].props.prop_mut("transform/position").unwrap().expr = Some(Expression { enabled: false, text: "comp(name)".into() }),
            4 => layers[0].parent = Some(LayerId(u64::MAX)),
            5 => layers[0].source = LayerSource::Model { item: child },
            _ => {}
        }
        let before = s.project.clone();
        let count = std::cell::Cell::new(0);
        let result = super::super::duplicate::stage(&s.scene_target().unwrap(), 16, &|| {
            count.set(count.get() + 1);
            case == 6 && count.get() > 10
        });
        assert!(result.is_err(), "{case}");
        assert!(Arc::ptr_eq(&before, &s.project));
    }
}

#[test]
fn depth_bounds_every_path_even_when_the_subtree_was_already_visited() {
    let (mut s, root, child) = nested();
    s.execute("comp.new", json!({"name":"Top","width":128,"height":128,"duration":3,"frameRate":30})).unwrap();
    for item in [root, child] {
        s.execute("layer.addItem", json!({"item":item.0})).unwrap();
    }
    let target = s.scene_target().unwrap();
    for depth in [0, 1, 17] {
        assert!(stage(&target, &Command::Duplicate { depth }, false, &|| false).is_err());
    }
    let (project, _, _) = stage(&target, &Command::Duplicate { depth: 2 }, false, &|| false).unwrap();
    assert_eq!(project.comps().count(), 6);
    let top = project.comp(project.find_by_name("Top 2").unwrap().id).unwrap();
    let main = project.comp(project.find_by_name("Main 3").unwrap().id).unwrap();
    let shared = main.layers[0].source.item();
    assert!(top.layers.iter().any(|l| l.source.item() == shared));
}

#[test]
fn oversized_dependencies_and_exhausted_ids_refuse_a_preview() {
    let (mut s, _, _) = nested();
    Arc::make_mut(&mut s.project).next_id = u64::MAX;
    assert!(stage(&s.scene_target().unwrap(), &Command::Duplicate { depth: 1 }, false, &|| false).is_err());
    let (mut s, _, child) = nested();
    let layers = &mut Arc::make_mut(&mut s.project).comp_mut(child).unwrap().layers;
    let layer = layers[0].clone();
    for _ in 0..512 {
        layers.push(layer.clone());
    }
    let error = stage(&s.scene_target().unwrap(), &Command::Duplicate { depth: 1 }, false, &|| false).err().unwrap();
    assert!(error.contains("512"));
}
