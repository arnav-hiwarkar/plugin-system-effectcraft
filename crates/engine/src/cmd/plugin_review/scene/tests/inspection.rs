use super::*;
use craft_plugin_review::{
    inspection::{MAX_ITEMS, MAX_LABEL_BYTES, Rules},
    library::{Catalog, Route},
    suite::Suite,
};

fn session() -> Session {
    let mut s = fixture(Command::Inspect(Rules { locked: true, duplicate_names: false, ..Default::default() }));
    s.state.selected_layers.clear();
    s
}

#[test]
fn only_active_stack_is_read_and_navigation_is_private() {
    let mut s = session();
    let child = s.active_comp_id().unwrap();
    s.execute("comp.new", json!({"name":"Main","width":128,"height":128,"duration":3,"frameRate":30})).unwrap();
    s.execute("layer.addItem", json!({"item":child.0})).unwrap();
    s.execute("layer.newSolid", json!({"width":12,"height":10})).unwrap();
    let id = s.active_comp_id().unwrap();
    let stack = &mut Arc::make_mut(&mut s.project).comp_mut(id).unwrap().layers;
    stack[0].name = "Local title".into();
    stack[0].switches.video = false;
    stack[1].switches.locked = true;
    s.state.selected_layers.clear();
    let before = s.project.clone();
    let undo = s.history.undo.len();
    assert!(s.scene_offer().is_err());
    let mut review = s.inspection_offer().unwrap();
    assert!(review.page(&s, 0).unwrap().is_none());
    let reply = s.execute("plugin.review.offer", json!({})).unwrap();
    assert_eq!(reply["enabled"], false);
    assert!(!reply.to_string().contains("Local title"));
    review.inspect(&s).unwrap();
    let first = review.page(&s, 0).unwrap().unwrap();
    assert_eq!((first.checked, first.count), (2, 2));
    assert_eq!(first.layer, Some((1, "Local title")));
    assert!(!first.issue.unwrap().contains("Local title"));
    assert_eq!(review.page(&s, 1).unwrap().unwrap().layer.unwrap().0, 2);
    assert!(review.page(&s, 2).is_err());
    assert!(review.inspect(&s).is_err());
    assert!(s.state.selected_layers.is_empty());
    assert!(Arc::ptr_eq(&before, &s.project));
    assert_eq!(s.history.undo.len(), undo);
}

#[test]
fn selection_round_trip_edit_undo_and_identical_import_retire_inspection() {
    let mut s = session();
    s.state.project_selection.clear();
    let mut review = s.inspection_offer().unwrap();
    let comp = s.active_comp_id().unwrap();
    s.execute("project.select", json!({"items":[comp.0]})).unwrap();
    s.execute("project.select", json!({"items":[]})).unwrap();
    assert!(review.inspect(&s).is_err());
    let mut review = s.inspection_offer().unwrap();
    let layer = s.active_comp().unwrap().layers[0].id;
    s.execute("layer.select", json!({"layers":[layer.0]})).unwrap();
    s.execute("layer.select", json!({"layers":[]})).unwrap();
    assert!(review.inspect(&s).is_err());
    let mut review = s.inspection_offer().unwrap();
    review.inspect(&s).unwrap();
    s.execute("layer.newSolid", json!({"width":10,"height":10})).unwrap();
    assert!(review.page(&s, 0).is_err());
    assert!(s.undo());
    assert!(review.page(&s, 0).is_err());
    let mut review = s.inspection_offer().unwrap();
    review.inspect(&s).unwrap();
    let bytes = s.plugin_review.tool_offer(Host::EffectCraft).unwrap().tool.pack().unwrap();
    s.plugin_review_import(&bytes).unwrap();
    assert!(review.page(&s, 0).is_err());
}

#[test]
fn file_and_suite_sources_must_still_match_at_inspect() {
    let mut s = session();
    let mut tool = s.plugin_review.tool_offer(Host::EffectCraft).unwrap().tool;
    let single = tool.pack().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("checks.craftplugin");
    std::fs::write(&path, &single).unwrap();
    s.plugin_review_import_file(&path).unwrap();
    let mut file = s.inspection_offer().unwrap();
    tool.id = "studio.example.second".into();
    let suite = Suite::build("studio.example.checks", "Checks", [1, 0, 0], &[single.clone(), tool.pack().unwrap()]).unwrap();
    std::fs::write(&path, suite).unwrap();
    assert!(file.inspect(&s).is_err());
    let catalog = Catalog::scan(dir.path(), || false).unwrap();
    let entry = catalog.entries.iter().find(|e| e.descriptor.status.id == tool.id).unwrap();
    assert_eq!(entry.target(Host::EffectCraft).unwrap().route, Route::Tool);
    s.plugin_review_entry(entry).unwrap();
    s.inspection_offer().unwrap().inspect(&s).unwrap();
    let mut pending = s.inspection_offer().unwrap();
    std::fs::write(&path, single).unwrap();
    assert!(pending.inspect(&s).is_err());
}

#[test]
fn oversize_stacks_and_names_never_yield_partial_reports() {
    let mut s = session();
    let id = s.active_comp_id().unwrap();
    let layers = &mut Arc::make_mut(&mut s.project).comp_mut(id).unwrap().layers;
    layers[0].name = "x".repeat(MAX_LABEL_BYTES);
    layers[1].name = "y".into();
    let mut review = s.inspection_offer().unwrap();
    assert!(review.inspect(&s).is_err());
    assert!(review.page(&s, 0).unwrap().is_none());
    drop(review);
    let layers = &mut Arc::make_mut(&mut s.project).comp_mut(id).unwrap().layers;
    layers[0].name.clear();
    while layers.len() <= MAX_ITEMS {
        layers.push(layers[0].clone());
    }
    let mut review = s.inspection_offer().unwrap();
    assert!(review.inspect(&s).is_err());
    assert!(review.page(&s, 0).unwrap().is_none());
}

#[test]
fn composition_findings_do_not_resolve_to_a_layer() {
    let mut s = fixture(Command::Inspect(Rules { max_pixels: 10, max_items: 1, ..Default::default() }));
    let mut review = s.inspection_offer().unwrap();
    review.inspect(&s).unwrap();
    for cursor in 0..2 {
        let page = review.page(&s, cursor).unwrap().unwrap();
        assert!(page.issue.is_some() && page.layer.is_none());
    }
    s.plugin_review_compare("invalid receipt").unwrap();
    assert!(review.page(&s, 0).is_err());
}
