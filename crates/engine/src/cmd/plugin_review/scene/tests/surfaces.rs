use super::*;
use effectcraft_project::{EmbeddedMesh, LightKind, Renderer, build};

fn ribbon(phase: f32) -> Surface {
    Surface::TwistedRibbon { cells: [16, 4], width: 0.6, twist: 1.5, phase }
}

fn preview(s: &Session, scene: &Scene) -> (Permission, Preview) {
    let p = s.enable_scene(scene).unwrap();
    approved_preview(s, p)
}

fn approved_preview(s: &Session, p: Permission) -> (Permission, Preview) {
    let (tx, rx) = std::sync::mpsc::channel();
    let task = s
        .preview_scene(&p, move || {
            let _ = tx.send(());
        })
        .unwrap();
    rx.recv().unwrap();
    (p, task.poll().unwrap().unwrap())
}

fn created() -> (Session, Tool) {
    let mut s = fixture(Command::Surface(ribbon(0.)));
    let cid = s.active_comp_id().unwrap();
    s.state.selected_layers.clear();
    Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().renderer = Renderer::Advanced3D;
    let mut scene = s.scene_offer().unwrap();
    scene.configure_surface(Some(ribbon(0.25))).unwrap();
    let (p, v) = preview(&s, &scene);
    s.apply_scene(p, v).unwrap();
    s.state.selected_layers = vec![s.active_comp().unwrap().layers[0].id];
    (s, scene.offer.tool)
}

fn reopen(s: &mut Session, path: &std::path::Path) {
    s.execute("file.closeProject", json!({})).unwrap();
    assert!(s.plugin_review_status().is_none());
    s.execute("file.open", json!({"path":path})).unwrap();
    assert!(s.plugin_review_status().is_none());
    s.state.selected_layers = vec![s.active_comp().unwrap().layers[0].id];
}

#[test]
fn reopened_ribbon_resets_only_geometry_and_undo_restores_the_adjusted_instance() {
    let (mut s, tool) = created();
    let cid = s.active_comp_id().unwrap();
    let comp = s.active_comp().unwrap().clone();
    let project = Arc::make_mut(&mut s.project);
    let light = build::layer(project, &comp, "Key", LayerSource::Light { kind: LightKind::Point }, (128, 128), None);
    let layers = &mut project.comp_mut(cid).unwrap().layers;
    layers.push(light);
    layers[0].name = "Animated ribbon".into();
    layers[0].props.prop_mut("materialOptions/roughness").unwrap().value = Value::Scalar(17.);
    layers[0].props.prop_mut("geometryOptions/depth").unwrap().keys.push(Keyframe::new(Tick::ZERO, Value::Scalar(22.)));
    s.plugin_review_clear();
    s.project = Arc::new(Project::from_json(&s.project.to_file_json().unwrap()).unwrap());
    assert!(s.scene_offer().is_err());
    s.plugin_review_import(&tool.pack().unwrap()).unwrap();
    let before = s.project.clone();
    let mut scene = s.scene_offer().unwrap();
    assert_eq!(scene.surface_settings(), Some(&ribbon(0.25)));
    scene.configure_surface(None).unwrap();
    let (p, v) = preview(&s, &scene);
    assert!(Arc::ptr_eq(&before, &s.project));
    s.apply_scene(p, v).unwrap();
    let mut expected = before.comp(cid).unwrap().clone();
    let actual = s.active_comp().unwrap();
    assert_ne!(expected.layers[0].source, actual.layers[0].source);
    expected.layers[0].source = actual.layers[0].source.clone();
    assert_eq!(actual, &expected);
    assert_eq!(s.scene_offer().unwrap().surface_settings(), Some(&ribbon(0.)));
    assert!(s.undo());
    assert_eq!(s.active_comp(), before.comp(cid));
}

#[test]
fn copies_locks_changed_packages_and_manual_vertices_are_never_replaced() {
    let (mut s, mut tool) = created();
    let cid = s.active_comp_id().unwrap();
    let id = s.state.selected_layers[0];
    let original = tool.pack().unwrap();
    tool.command = Command::Surface(ribbon(0.5));
    s.plugin_review_import(&tool.pack().unwrap()).unwrap();
    assert!(s.scene_offer().is_err());
    s.plugin_review_import(&original).unwrap();
    let project = Arc::make_mut(&mut s.project);
    let copy_id = LayerId(project.alloc());
    let layers = &mut project.comp_mut(cid).unwrap().layers;
    let mut copy = layers[0].clone();
    copy.id = copy_id;
    layers.push(copy);
    s.state.selected_layers = vec![copy_id];
    assert!(s.scene_offer().is_err());
    let inventory = saved::Inventory::inspect(&s).unwrap();
    assert!(matches!(inventory.state(1, &s, None), saved::State::Note(note) if note.contains("original")));
    s.state.selected_layers = vec![id, copy_id];
    assert!(s.scene_offer().is_err());
    s.state.selected_layers = vec![id];
    assert!(s.scene_offer().is_ok());
    Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layers[0].switches.locked = true;
    assert!(s.scene_offer().is_err());
    let layer = &mut Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layers[0];
    layer.switches.locked = false;
    let LayerSource::Mesh { geometry } = &mut layer.source else { panic!() };
    let mut vertices = geometry.vertices().to_vec();
    vertices[0][0] = 0.;
    let mut changed = EmbeddedMesh::new(vertices, geometry.triangles().to_vec()).unwrap();
    changed.set_surface_recipe(geometry.surface_recipe().unwrap().into()).unwrap();
    *geometry = changed.into();
    assert!(s.scene_offer().is_err());
    let inventory = saved::Inventory::inspect(&s).unwrap();
    assert!(matches!(inventory.state(0, &s, None), saved::State::Note(note) if note.contains("Changed geometry")));
    let dir = tempfile::tempdir().unwrap();
    tool.version = [2, 0, 0];
    std::fs::write(dir.path().join("new.craftplugin"), tool.pack().unwrap()).unwrap();
    let catalog = craft_plugin_review::library::Catalog::scan(dir.path(), || false).unwrap();
    assert!(inventory.review_upgrade(0, &mut s, Some(&catalog)).is_err());
    let changed = s.active_comp().unwrap().layers[0].source.clone();
    let path = dir.path().join("edited.ecproj");
    s.execute("file.saveAs", json!({"path":path})).unwrap();
    reopen(&mut s, &path);
    assert!(!inventory.current(&s));
    assert_eq!(s.active_comp().unwrap().layers[0].source, changed);
    let inventory = saved::Inventory::inspect(&s).unwrap();
    assert!(matches!(inventory.state(0, &s, Some(&catalog)), saved::State::Note(note) if note.contains("Changed geometry")));
    assert!(inventory.review_upgrade(0, &mut s, Some(&catalog)).is_err());
    s.plugin_review_import(&original).unwrap();
    assert!(s.scene_offer().is_err());
}

#[test]
fn adjustments_require_current_selection_approval_and_a_matching_preview() {
    let (mut s, tool) = created();
    let before = s.project.clone();
    let mut scene = s.scene_offer().unwrap();
    scene.configure_surface(Some(ribbon(-0.5))).unwrap();
    let (p, v) = preview(&s, &scene);
    scene.configure_surface(None).unwrap();
    assert!(s.check_scene(&scene, Some(&p)).is_err());
    let other = s.enable_scene(&scene).unwrap();
    assert!(s.apply_scene(other, v).is_err());
    assert!(scene.configure_surface(Some(ribbon(2.))).is_err());
    assert!(s.enable_scene(&scene).is_err());
    scene.configure_surface(None).unwrap();
    let (p, v) = preview(&s, &scene);
    s.plugin_review_import(&tool.pack().unwrap()).unwrap();
    assert!(s.apply_scene(p, v).is_err());
    let mut scene = s.scene_offer().unwrap();
    scene.configure_surface(None).unwrap();
    let (p, v) = preview(&s, &scene);
    s.state.selected_layers.clear();
    assert!(s.apply_scene(p, v).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
}

#[test]
fn missing_oversized_and_future_hints_leave_the_native_mesh_readable() {
    let (mut s, _) = created();
    let cid = s.active_comp_id().unwrap();
    let LayerSource::Mesh { geometry } = &s.active_comp().unwrap().layers[0].source else { panic!() };
    let original = geometry.clone();
    let mut value = serde_json::to_value(&*original).unwrap();
    let mut future: serde_json::Value = serde_json::from_str(original.surface_recipe().unwrap()).unwrap();
    future["schema"] = json!(2);
    for hint in [None, Some(json!(future.to_string())), Some(json!("x".repeat(4096))), Some(json!({"bad":1}))] {
        value.as_object_mut().unwrap().remove("surface_recipe");
        if let Some(hint) = hint {
            value["surface_recipe"] = hint;
        }
        let mesh: EmbeddedMesh = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(mesh.vertices(), original.vertices());
        assert_eq!(mesh.triangles(), original.triangles());
        Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layers[0].source = LayerSource::Mesh { geometry: mesh.into() };
        assert!(s.scene_offer().is_err());
    }
}

#[test]
fn unknown_surface_records_round_trip_without_becoming_editable() {
    use craft_plugin_review::library::Catalog;
    use saved::{Inventory, State};
    let (mut s, mut tool) = created();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("surface.ecproj");
    let package = tool.pack().unwrap();
    std::fs::write(dir.path().join("original.craftplugin"), &package).unwrap();
    tool.version = [2, 0, 0];
    std::fs::write(dir.path().join("new.craftplugin"), tool.pack().unwrap()).unwrap();
    let catalog = Catalog::scan(dir.path(), || false).unwrap();
    let LayerSource::Mesh { geometry } = &s.active_comp().unwrap().layers[0].source else { panic!() };
    let original = geometry.clone();
    let text = original.surface_recipe().unwrap();
    let record: serde_json::Value = serde_json::from_str(text).unwrap();
    let mut future = record.clone();
    future["schema"] = json!(99);
    let fields = ["schema", "id", "version", "digest", "comp", "layer", "settings", "output"];
    let positional = serde_json::Value::Array(fields.into_iter().map(|k| record[k].clone()).collect());
    let project = s.project.to_file_json().unwrap();
    let marker = serde_json::to_string(text).unwrap();
    let mut limit = json!({"extra":""});
    let room = 2048 - limit.to_string().len();
    limit["extra"] = json!("ø".repeat(room / 2));
    for hint in [record, json!(future.to_string()), future, json!(positional.to_string()), positional, limit] {
        std::fs::write(&path, project.replacen(&marker, &hint.to_string(), 1)).unwrap();
        reopen(&mut s, &path);
        s.execute("file.save", json!({})).unwrap();
        reopen(&mut s, &path);
        let LayerSource::Mesh { geometry } = &s.active_comp().unwrap().layers[0].source else { panic!() };
        assert_eq!(original.vertices(), geometry.vertices());
        assert_eq!(original.triangles(), geometry.triangles());
        assert_eq!(serde_json::to_value(geometry).unwrap()["surface_recipe"], hint);
        let inventory = Inventory::inspect(&s).unwrap();
        assert!(matches!(inventory.state(0, &s, Some(&catalog)), State::Note(note) if note.contains("Unsupported")));
        assert!(inventory.review_upgrade(0, &mut s, Some(&catalog)).is_err());
        s.plugin_review_import(&package).unwrap();
        assert!(s.scene_offer().is_err());
    }
    let oversized = json!({"extra":"ø".repeat(1024)});
    std::fs::write(&path, project.replacen(&marker, &oversized.to_string(), 1)).unwrap();
    reopen(&mut s, &path);
    let LayerSource::Mesh { geometry } = &s.active_comp().unwrap().layers[0].source else { panic!() };
    assert!(!geometry.has_surface_recipe());
    assert_eq!(original.vertices(), geometry.vertices());
    assert_eq!(original.triangles(), geometry.triangles());
}

#[test]
fn saved_review_needs_a_current_layer_and_original_file_at_consent() {
    use craft_plugin_review::library::Catalog;
    use saved::{Inventory, State};
    let (mut s, mut tool) = created();
    s.plugin_review_clear();
    s.project = Arc::new(Project::from_json(&s.project.to_file_json().unwrap()).unwrap());
    let before = s.project.clone();
    let selected = s.state.selected_layers.clone();
    let inventory = Inventory::inspect(&s).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("surface.craftplugin");
    let scan = || Catalog::scan(dir.path(), || false).unwrap();
    assert!(matches!(inventory.state(0, &s, Some(&scan())), State::Note(note) if note.contains("Missing")));
    let original = tool.pack().unwrap();
    std::fs::write(&path, &original).unwrap();
    let catalog = scan();
    tool.command = Command::Surface(ribbon(0.5));
    let changed = tool.pack().unwrap();
    std::fs::write(&path, &changed).unwrap();
    assert!(matches!(inventory.state(0, &s, Some(&scan())), State::Note(note) if note.contains("Changed")));
    std::fs::write(dir.path().join("original.craftplugin"), &original).unwrap();
    assert!(matches!(inventory.state(0, &s, Some(&scan())), State::Note(note) if note.contains("Ambiguous")));
    assert_eq!(selected, s.state.selected_layers);
    assert!(s.plugin_review_status().is_none());
    s.state.selected_layers.clear();
    assert!(matches!(inventory.state(0, &s, Some(&catalog)), State::Note(_)));
    s.state.selected_layers = selected;
    let State::Review(entry) = inventory.state(0, &s, Some(&catalog)) else { panic!() };
    assert!(s.plugin_review_entry(entry).is_err());
    std::fs::write(&path, &original).unwrap();
    assert!(!s.plugin_review_entry(entry).unwrap().enabled);
    let scene = s.scene_offer().unwrap();
    assert!(scene.regenerates_surface());
    std::fs::write(&path, changed).unwrap();
    assert!(inventory.enable(0, &path, &s, Some(&catalog), &scene).is_err());
    std::fs::write(&path, original).unwrap();
    let mut redirected = catalog.clone();
    redirected.entries[0].path = dir.path().join("original.craftplugin");
    assert!(inventory.enable(0, &path, &s, Some(&redirected), &scene).is_err());
    assert!(inventory.enable(0, &path, &s, Some(&catalog), &scene).is_ok());
    assert!(Arc::ptr_eq(&before, &s.project));
    s.project = Arc::new((*before).clone());
    assert!(matches!(inventory.state(0, &s, Some(&catalog)), State::Note(_)));
    assert!(inventory.enable(0, &path, &s, Some(&catalog), &scene).is_err());
}

#[test]
fn explicit_upgrade_compares_both_meshes_and_undo_restores_exact_recovery() {
    use craft_plugin_review::library::Catalog;
    use saved::{Inventory, State};
    let (mut s, mut tool) = created();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("original.craftplugin"), tool.pack().unwrap()).unwrap();
    tool.version = [1, 1, 0];
    tool.command = Command::Surface(ribbon(-0.5));
    let path = dir.path().join("new.craftplugin");
    std::fs::write(&path, tool.pack().unwrap()).unwrap();
    let catalog = Catalog::scan(dir.path(), || false).unwrap();
    let cid = s.active_comp_id().unwrap();
    Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layers[0].name = "My ribbon".into();
    let before = s.project.clone();
    let inventory = Inventory::inspect(&s).unwrap();
    let State::Review(original) = inventory.state(0, &s, Some(&catalog)) else { panic!() };
    let mut scene = inventory.review_upgrade(0, &mut s, Some(&catalog)).unwrap();
    assert!(!s.plugin_review_status().unwrap().enabled);
    assert!(s.scene_offer().is_err());
    assert!(scene.description.contains(&original.descriptor.status.digest));
    assert!(scene.description.contains(&scene.offer.status.digest));
    assert_eq!(scene.surface_settings(), Some(&ribbon(0.25)));
    scene.configure_surface(None).unwrap();
    assert_eq!(scene.surface_settings(), Some(&ribbon(-0.5)));
    let p = inventory.enable(0, &path, &s, Some(&catalog), &scene).unwrap();
    let (p, v) = approved_preview(&s, p);
    let (old, new) = v.frames().split_at(v.frames().len() / 2);
    assert_eq!(old.len(), new.len());
    assert!(old.iter().zip(new).any(|(a, b)| a.lines != b.lines));
    assert!(Arc::ptr_eq(&before, &s.project));
    s.apply_scene(p, v).unwrap();
    let mut expected = before.comp(cid).unwrap().clone();
    expected.layers[0].source = s.active_comp().unwrap().layers[0].source.clone();
    assert_eq!(s.active_comp(), Some(&expected));
    assert_eq!(s.scene_offer().unwrap().surface_settings(), Some(&ribbon(-0.5)));
    assert!(s.undo());
    assert_eq!(s.active_comp(), before.comp(cid));
    s.plugin_review_entry(original).unwrap();
    assert_eq!(s.scene_offer().unwrap().surface_settings(), Some(&ribbon(0.25)));
}

#[test]
fn upgrade_refuses_incompatible_ambiguous_and_stale_sources() {
    use craft_plugin_review::library::Catalog;
    let (mut s, mut tool) = created();
    let before = s.project.clone();
    let inventory = saved::Inventory::inspect(&s).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("candidate.craftplugin");
    let scan = |tool: &Tool| {
        std::fs::write(&path, tool.pack().unwrap()).unwrap();
        Catalog::scan(dir.path(), || false).unwrap()
    };
    tool.command = Command::Surface(ribbon(0.5));
    assert!(inventory.upgrade(0, &s, Some(&scan(&tool))).is_none());
    tool.version = [2, 0, 0];
    let catalog = scan(&tool);
    let mut duplicate = catalog.clone();
    duplicate.entries.push(catalog.entries[0].clone());
    assert!(inventory.upgrade(0, &s, Some(&duplicate)).is_none());
    let mut future = catalog.clone();
    future.entries[0].descriptor.status.schema = "craft.tool.2";
    assert!(inventory.upgrade(0, &s, Some(&future)).is_none());
    let mut other = tool.clone();
    other.id = "studio.other.surface".into();
    assert!(inventory.upgrade(0, &s, Some(&scan(&other))).is_none());
    other.id = tool.id.clone();
    other.command = Command::Surface(Surface::WaveSheet { cells: [8, 4], cycles: [2, 1], amplitude: 0.2, phase: 0. });
    let incompatible = scan(&other);
    let previous = s.plugin_review_status();
    assert!(inventory.upgrade(0, &s, Some(&incompatible)).is_none());
    assert!(inventory.review_upgrade(0, &mut s, Some(&incompatible)).is_err());
    assert_eq!(s.plugin_review_status(), previous);
    assert!(inventory.review_upgrade(0, &mut s, Some(&catalog)).is_err());
    let catalog = scan(&tool);
    let scene = inventory.review_upgrade(0, &mut s, Some(&catalog)).unwrap();
    let enable = || inventory.enable(0, &path, &s, Some(&catalog), &scene);
    let p = enable().unwrap();
    scan(&other);
    assert!(enable().is_err());
    assert!(s.preview_scene(&p, || {}).is_err());
    scan(&tool);
    assert!(s.preview_scene(&p, || {}).is_err());
    let (p, v) = approved_preview(&s, enable().unwrap());
    scan(&other);
    assert!(s.apply_scene(p, v).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
}

#[test]
fn upgrade_ranks_only_compatible_shapes_without_opening_files_during_discovery() {
    use craft_plugin_review::library::Catalog;
    let (mut s, mut tool) = created();
    let inventory = saved::Inventory::inspect(&s).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let candidate = dir.path().join("candidate.craftplugin");
    tool.version = [1, 1, 0];
    std::fs::write(dir.path().join("earlier.craftplugin"), tool.pack().unwrap()).unwrap();
    tool.version = [1, 2, 0];
    std::fs::write(&candidate, tool.pack().unwrap()).unwrap();
    // A wave sheet shares the ribbon's record schema but cannot regenerate it.
    tool.version = [2, 0, 0];
    tool.command = Command::Surface(Surface::WaveSheet { cells: [8, 4], cycles: [2, 1], amplitude: 0.2, phase: 0. });
    std::fs::write(dir.path().join("wave.craftplugin"), tool.pack().unwrap()).unwrap();
    let mut catalog = Catalog::scan(dir.path(), || false).unwrap();
    let prior = s.plugin_review_status();
    std::fs::remove_file(&candidate).unwrap();
    assert_eq!(inventory.upgrade(0, &s, Some(&catalog)).unwrap().path, candidate);
    assert_eq!(s.plugin_review_status(), prior);
    assert!(inventory.review_upgrade(0, &mut s, Some(&catalog)).is_err());
    let stale = catalog.entries.iter_mut().find(|e| e.path == candidate).unwrap();
    stale.descriptor.contract.saved_schema = Some((craft_plugin_review::library::Host::EffectCraft, 2));
    assert_eq!(inventory.upgrade(0, &s, Some(&catalog)).unwrap().descriptor.status.version, [1, 1, 0]);
    // Restoring an equivalent project snapshot must still retire its old inventory.
    s.project = Arc::new((*s.project).clone());
    assert!(inventory.upgrade(0, &s, Some(&catalog)).is_none());
}

#[test]
fn upgrade_can_keep_geometry_and_save_only_the_new_identity() {
    use craft_plugin_review::library::Catalog;
    let (mut s, mut tool) = created();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("upgraded.ecproj");
    let layer = s.state.selected_layers[0].0;
    s.execute("prop.set", json!({"layer":layer,"path":"materialOptions/roughness","value":17})).unwrap();
    s.execute("file.saveAs", json!({"path":project})).unwrap();
    reopen(&mut s, &project);
    let before = s.project.clone();
    let inventory = saved::Inventory::inspect(&s).unwrap();
    let empty = Catalog::scan(dir.path(), || false).unwrap();
    assert!(matches!(inventory.state(0, &s, Some(&empty)), saved::State::Note(note) if note.contains("Missing")));
    let path = dir.path().join("candidate.craftplugin");
    tool.version = [1, 0, 1];
    std::fs::write(&path, tool.pack().unwrap()).unwrap();
    let catalog = Catalog::scan(dir.path(), || false).unwrap();
    assert!(matches!(inventory.state(0, &s, Some(&catalog)), saved::State::Note(note) if note.contains("Changed")));
    assert!(s.plugin_review_status().is_none());
    let scene = inventory.review_upgrade(0, &mut s, Some(&catalog)).unwrap();
    let p = inventory.enable(0, &path, &s, Some(&catalog), &scene).unwrap();
    let (p, v) = approved_preview(&s, p);
    let (old, new) = v.frames().split_at(v.frames().len() / 2);
    assert!(old.iter().zip(new).all(|(a, b)| a.lines == b.lines));
    s.apply_scene(p, v).unwrap();
    s.project = Arc::new(Project::from_json(&s.project.to_file_json().unwrap()).unwrap());
    let c = s.active_comp().unwrap();
    let LayerSource::Mesh { geometry: original } = &before.comp(s.active_comp_id().unwrap()).unwrap().layers[0].source else { panic!() };
    let LayerSource::Mesh { geometry: upgraded } = &c.layers[0].source else { panic!() };
    assert_eq!(original.vertices(), upgraded.vertices());
    assert_eq!(original.triangles(), upgraded.triangles());
    assert_ne!(original.surface_recipe(), upgraded.surface_recipe());
    assert_eq!(s.scene_offer().unwrap().surface_settings(), Some(&ribbon(0.25)));
    let updated = upgraded.clone();
    s.execute("file.save", json!({})).unwrap();
    reopen(&mut s, &project);
    assert!(!inventory.current(&s));
    let LayerSource::Mesh { geometry } = &s.active_comp().unwrap().layers[0].source else { panic!() };
    assert_eq!(geometry, &updated);
    assert_eq!(s.active_comp().unwrap().layers[0].props, before.comp(s.active_comp_id().unwrap()).unwrap().layers[0].props);
    let inventory = saved::Inventory::inspect(&s).unwrap();
    assert!(matches!(inventory.state(0, &s, Some(&catalog)), saved::State::Review(_)));
    assert!(inventory.upgrade(0, &s, Some(&catalog)).is_none());
    assert!(s.scene_offer().is_err());
}

#[test]
fn inspection_bounds_native_effects_and_leaves_unknown_hints_intact() {
    use effectcraft_project::PropGroup;
    let (mut s, _) = created();
    let cid = s.active_comp_id().unwrap();
    let layers = &mut Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layers;
    let LayerSource::Mesh { geometry } = &mut layers[0].source else { panic!() };
    Arc::make_mut(geometry).set_surface_recipe(r#"{"schema":99,"unknown":true}"#.into()).unwrap();
    let effects = layers[1].props.sub_mut("effects").unwrap();
    for uid in 10000..10100 {
        effects.children.push(PropGroup::new(uid, effectcraft_effects::optics::ID, "Renamed").into());
    }
    let before = s.project.to_file_json().unwrap();
    let inventory = saved::Inventory::inspect(&s).unwrap();
    assert!(inventory.partial && inventory.rows().len() < 100);
    assert!(matches!(inventory.state(0, &s, None), saved::State::Note(note) if note.contains("Unsupported")));
    assert!(matches!(inventory.state(1, &s, None), saved::State::Note(note) if note.contains("Native only")));
    assert_eq!(before, s.project.to_file_json().unwrap());
}

#[test]
fn lathe_selection_reopens_the_edited_profile_and_guards_its_schema() {
    let default = Surface::Lathe { segments: 12, points: vec![[0.2, -0.5], [0.3, 0.5]], phase: 0.0 };
    let edited = Surface::Lathe { segments: 127, points: (0..32).map(|i| [0.12345678, i as f32 / 31.0]).collect(), phase: 0.125 };
    let mut s = fixture(Command::Surface(default.clone()));
    let cid = s.active_comp_id().unwrap();
    s.state.selected_layers.clear();
    Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().renderer = Renderer::Advanced3D;
    let mut scene = s.scene_offer().unwrap();
    assert!(scene.configure_surface(Some(ribbon(0.))).is_err());
    scene.configure_surface(Some(edited.clone())).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut tool = scene.offer.tool.clone();
    std::fs::write(dir.path().join("original.craftplugin"), tool.pack().unwrap()).unwrap();
    tool.version = [1, 1, 0];
    std::fs::write(dir.path().join("updated.craftplugin"), tool.pack().unwrap()).unwrap();
    tool.version = [2, 0, 0];
    tool.command = Command::Surface(ribbon(0.));
    std::fs::write(dir.path().join("ribbon.craftplugin"), tool.pack().unwrap()).unwrap();
    let catalog = craft_plugin_review::library::Catalog::scan(dir.path(), || false).unwrap();
    let (p, v) = preview(&s, &scene);
    assert_eq!(v.frames()[0].lines[0].len(), 128);
    s.apply_scene(p, v).unwrap();
    s.project = Arc::new(Project::from_json(&s.project.to_file_json().unwrap()).unwrap());
    let layer = &s.active_comp().unwrap().layers[0];
    let id = layer.id;
    let LayerSource::Mesh { geometry } = &layer.source else { panic!() };
    assert_eq!(geometry.vertices().len(), 4096);
    let mut hint: serde_json::Value = serde_json::from_str(geometry.surface_recipe().unwrap()).unwrap();
    assert_eq!(hint["schema"], json!(2));
    s.state.selected_layers = vec![id];
    let inventory = saved::Inventory::inspect(&s).unwrap();
    assert!(matches!(inventory.state(0, &s, Some(&catalog)), saved::State::Review(_)));
    assert_eq!(inventory.upgrade(0, &s, Some(&catalog)).unwrap().descriptor.status.version, [1, 1, 0]);
    let before = s.project.clone();
    let mut scene = s.scene_offer().unwrap();
    assert_eq!(scene.surface_settings(), Some(&edited));
    scene.configure_surface(None).unwrap();
    assert_eq!(scene.surface_settings(), Some(&default));
    let (p, v) = preview(&s, &scene);
    s.state.selected_layers.clear();
    assert!(s.apply_scene(p, v).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
    s.state.selected_layers = vec![id];
    let mut scene = s.scene_offer().unwrap();
    scene.configure_surface(None).unwrap();
    let (p, v) = preview(&s, &scene);
    s.apply_scene(p, v).unwrap();
    assert_eq!(s.active_comp().unwrap().layers[0].id, id);
    assert!(s.undo());
    assert_eq!(s.active_comp(), before.comp(cid));
    s.state.selected_layers = vec![id];
    for schema in [1, 3] {
        hint["schema"] = json!(schema);
        let layer = &mut Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layers[0];
        let LayerSource::Mesh { geometry } = &mut layer.source else { panic!() };
        Arc::make_mut(geometry).set_surface_recipe(hint.to_string()).unwrap();
        assert!(s.scene_offer().is_err());
        let inventory = saved::Inventory::inspect(&s).unwrap();
        assert!(matches!(inventory.state(0, &s, None), saved::State::Note(note) if note.contains("Unsupported")));
    }
}
