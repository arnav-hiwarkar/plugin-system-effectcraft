mod cleanup;
mod cloning;
mod duplicate;
mod inspection;
mod layout;
mod surfaces;
use super::*;
use craft_plugin_review::tool::Tool;
use effectcraft_project::LayerId;
use serde_json::json;
use std::sync::Arc;

fn fixture(command: Command) -> Session {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Stage","width":128,"height":128,"duration":3,"frameRate":30})).unwrap();
    let cid = s.active_comp_id().unwrap();
    let mut layers = Vec::new();
    for [x, y] in [[20., 40.], [50., 40.], [80., 40.], [60., 40.], [30., 60.]] {
        let id = LayerId(s.execute("layer.newSolid", json!({"width":12,"height":10})).unwrap()["layer"].as_u64().unwrap());
        let layer = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layer_mut(id).unwrap();
        layer.props.prop_mut("transform/position").unwrap().value = Value::Vec3([x, y, 0.]);
        layers.push(id);
    }
    s.state.selected_layers = layers;
    let tool = Tool { schema: "craft.tool.1".into(), id: "studio.example.scene".into(), title: "Scene".into(), version: [1, 0, 0], command };
    s.plugin_review_import(&tool.pack().unwrap()).unwrap();
    s
}

fn proposal(s: &Session) -> (Permission, Preview) {
    let scene = s.scene_offer().unwrap();
    let p = s.enable_scene(&scene).unwrap();
    let ticket = p.grant.begin(&s.plugin_review, &scene.target).unwrap();
    let (project, frames, summary) = scene.stage_command(false, &|| false).unwrap();
    (p, Preview { filter_files: Default::default(), ticket, project, frames, summary, images: vec![], output: None })
}

#[test]
fn both_controls_drive_the_bend_without_editing_the_controls() {
    let mut s = fixture(Command::Rig(rig::Rig::default()));
    let cid = s.active_comp_id().unwrap();
    let ids = s.state.selected_layers.clone();
    for (slot, from, to) in [(3, [60., 40., 0.], [70., 40., 0.]), (4, [30., 60., 0.], [30., 20., 0.])] {
        let l = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layer_mut(ids[slot]).unwrap();
        let p = l.props.prop_mut("transform/position").unwrap();
        p.keys = vec![Keyframe::new(Tick::ZERO, Value::Vec3(from)), Keyframe::new(Tick::from_seconds_f64(1.), Value::Vec3(to))];
    }
    let before = s.project.clone();
    let (p, preview) = proposal(&s);
    assert!(Arc::ptr_eq(&before, &s.project));
    let first = &preview.frames[0].lines[0];
    let last = &preview.frames.last().unwrap().lines[0];
    assert!(first[1][1] > 40. && last[1][1] < 40. && last[2][0] > first[2][0]);
    s.apply_scene(p, preview).unwrap();
    for &id in &ids[3..] {
        assert_eq!(before.comp(cid).unwrap().layer(id), s.active_comp().unwrap().layer(id));
    }
    for &id in &ids[..2] {
        let keys = &s.active_comp().unwrap().layer(id).unwrap().props.prop("transform/rotation").unwrap().keys;
        assert_ne!(keys.first().unwrap().value, keys.last().unwrap().value);
    }
    assert!(s.scene_offer().is_err());
    assert!(s.undo());
    assert_eq!(before.comp(cid), s.active_comp());
}

#[test]
fn jointed_solids_fall_into_contact_and_bake_as_one_edit() {
    let joint = bodies::Joint { a: 0, b: 1, anchor_a: [0.; 2], anchor_b: [0.; 2], length: 30. };
    let mut s = fixture(Command::Bodies(bodies::Settings { floor: 95., joints: vec![joint], ..Default::default() }));
    s.state.selected_layers.truncate(2);
    let before = s.project.clone();
    let (p, preview) = proposal(&s);
    assert!(!preview.summary.ends_with("· 0 contact starts"));
    assert!(preview.frames.last().unwrap().lines[0][0][1] > preview.frames[0].lines[0][0][1]);
    s.apply_scene(p, preview).unwrap();
    for &id in &s.state.selected_layers {
        let l = s.active_comp().unwrap().layer(id).unwrap();
        for name in ["position", "rotation"] {
            assert!(l.transform().unwrap().get(name).unwrap().keys.len() > 1);
        }
    }
    assert!(s.undo());
    assert_eq!(before.comp(s.active_comp_id().unwrap()), s.active_comp());
}

#[test]
fn reject_alias_parent_and_collapsed_rest() {
    let mut s = fixture(Command::Rig(rig::Rig::default()));
    let ids = s.state.selected_layers.clone();
    s.state.selected_layers[4] = ids[1];
    assert!(s.scene_offer().is_err());
    s.state.selected_layers = ids.clone();
    let cid = s.active_comp_id().unwrap();
    Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layer_mut(ids[3]).unwrap().parent = Some(ids[0]);
    assert!(s.scene_offer().is_err());
    let c = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap();
    c.layer_mut(ids[3]).unwrap().parent = None;
    c.layer_mut(ids[1]).unwrap().props.prop_mut("transform/position").unwrap().value = Value::Vec3([20., 40., 0.]);
    let scene = s.scene_offer().unwrap();
    assert!(stage(&scene.target, &scene.offer.tool.command, false, &|| false).is_err());
}

#[test]
fn stale_order_replaced_ticket_and_cancel_keep_project_untouched() {
    let mut s = fixture(Command::Rig(rig::Rig::default()));
    let before = s.project.clone();
    let (p, v) = proposal(&s);
    s.state.selected_layers.swap(3, 4);
    assert!(s.apply_scene(p, v).is_err());
    s.state.selected_layers.swap(3, 4);
    let (p, v) = proposal(&s);
    let _new = p.grant.begin(&s.plugin_review, &p.scene.target).unwrap();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    p.cancel();
    assert!(s.apply_scene(p, v).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
}

#[test]
fn library_replacement_revokes_even_identical_bytes_and_failed_reads() {
    let mut s = fixture(Command::Rig(rig::Rig::default()));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rig.craftplugin");
    let bytes = s.scene_offer().unwrap().offer.tool.pack().unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let catalog = craft_plugin_review::library::Catalog::scan(dir.path(), || false).unwrap();
    let entry = catalog.entries.first().unwrap();
    let (grant, preview) = proposal(&s);
    assert!(!s.plugin_review_entry(entry).unwrap().enabled);
    assert!(s.apply_scene(grant, preview).is_err());
    let (grant, preview) = proposal(&s);
    std::fs::write(&path, b"invalid").unwrap();
    let before = s.project.clone();
    assert!(s.apply_scene(grant, preview).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
    std::fs::write(&path, bytes).unwrap();
    s.plugin_review_entry(entry).unwrap();
    let (grant, preview) = proposal(&s);
    std::fs::write(&path, b"invalid").unwrap();
    assert!(s.plugin_review_entry(entry).is_err());
    assert!(s.apply_scene(grant, preview).is_err());
    assert!(s.plugin_review_status().is_none());
}

fn transfer(s: &Session, path: &std::path::Path, export: bool) -> (Permission, Preview) {
    let scene = s.choose_scene_art(s.scene_offer().unwrap(), path.into(), export).unwrap();
    let p = s.enable_scene(&scene).unwrap();
    let ticket = p.grant.begin(&s.plugin_review, &scene.target).unwrap();
    let (project, frames, summary, output) = art::stage(&scene, &|| false).unwrap();
    (p, Preview { filter_files: Default::default(), ticket, project, frames, summary, images: vec![], output })
}

#[test]
fn mask_transfer_is_bound_to_vertices_bytes_and_new_destination() {
    let mut s = fixture(Command::Art { fit: false });
    s.state.selected_layers.truncate(1);
    let id = s.state.selected_layers[0];
    let cid = s.active_comp_id().unwrap();
    let uid =
        s.execute("mask.new", json!({"vertices":[[1,2],[4,5]],"inTangents":[[-2,-3],[-1,-1]],"outTangents":[[3,4],[5,6]]})).unwrap()["mask"].as_u64().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("outline.json");
    let before = s.project.clone();
    let (p, v) = transfer(&s, &path, true);
    let selection = std::mem::take(&mut s.state.selected_vertices);
    assert!(s.apply_scene(p, v).is_err());
    assert!(!path.exists());
    s.state.selected_vertices = selection;
    let (p, v) = transfer(&s, &path, true);
    s.apply_scene(p, v).unwrap();
    assert!(Arc::ptr_eq(&before, &s.project));
    let bytes = std::fs::read(&path).unwrap();
    let (p, v) = transfer(&s, &path, true);
    assert!(s.apply_scene(p, v).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    let (p, v) = transfer(&s, &path, false);
    let mut changed = bytes.clone();
    changed.push(b' ');
    std::fs::write(&path, changed).unwrap();
    assert!(s.apply_scene(p, v).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
    let (p, v) = transfer(&s, &path, false);
    s.apply_scene(p, v).unwrap();
    let reopened = Project::from_json(&s.project.to_file_json().unwrap()).unwrap();
    let masks = reopened.comp(cid).unwrap().layer(id).unwrap().props.sub("masks").unwrap();
    assert_eq!(masks.children.len(), 2);
    assert_ne!(masks.children[1].uid(), uid);
    let path_value = |i: usize| masks.children[i].as_group().unwrap().get("path").unwrap().value.clone();
    assert_eq!(path_value(0), path_value(1));
    assert!(s.undo());
    assert_eq!(s.active_comp(), before.comp(cid));
}

#[test]
fn native_emitter_scrubs_through_coincident_events_after_reopen() {
    use craft_plugin_review::field::emitter::{Emitter, Geometry, HZ};
    let e = Emitter { geometry: Geometry::Point { at: [0.5, 0.5] }, burst: 1, rate: 2, lifetime: 60, duration: 61, ..Default::default() };
    let mut s = fixture(Command::Emitter(e.clone()));
    s.state.selected_layers.clear();
    let before = s.project.clone();
    let scene = s.scene_offer().unwrap();
    let permission = s.enable_scene(&scene).unwrap();
    let ticket = permission.grant.begin(&s.plugin_review, &scene.target).unwrap();
    assert!(particles::stage(&scene, &e, &|| true).is_err());
    let (project, frames, summary) = particles::stage(&scene, &e, &|| false).unwrap();
    assert_eq!(frames[59].particles.len(), 2);
    assert_eq!(frames[60].particles.len(), 1);
    assert!(frames[120].particles.is_empty());
    let preview = Preview { filter_files: Default::default(), ticket, project, frames, summary, images: vec![], output: None };
    s.apply_scene(permission, preview).unwrap();
    let reopened = Project::from_json(&s.project.to_file_json().unwrap()).unwrap();
    let cid = scene.target.comp;
    let comp = reopened.comp(cid).unwrap();
    let layer = comp.layers.first().unwrap();
    assert_eq!(layer.markers[1].comment, "Death 0, Death 1, Birth 2");
    let contents = layer.props.sub("contents").unwrap();
    let render = |tick: i64| {
        let at = scene.target.time + Tick::from_units(tick, i64::from(HZ));
        let ctx = effectcraft_render::EvalCtx::new(&reopened, cid, comp, at);
        effectcraft_render::shapes::render(&ctx, layer, contents, 1.).img.data
    };
    let late = render(60);
    assert!(late.iter().any(|p| p[3] > 0.));
    assert!(render(120).iter().all(|p| p[3] == 0.));
    assert!(render(0).iter().any(|p| p[3] > 0.));
    assert_eq!(late, render(60));
    assert!(s.undo());
    assert_eq!(before.comp(cid), s.active_comp());
}

#[test]
fn emitter_reads_only_the_selected_closed_outline_in_composition_pixels() {
    use craft_plugin_review::field::emitter::{Emitter, Geometry};
    let e = Emitter { geometry: Geometry::Mask, burst: 4, rate: 0, lifetime: 2, ..Default::default() };
    let mut s = fixture(Command::Emitter(e.clone()));
    s.state.selected_layers.truncate(1);
    s.state.selected_vertices.clear();
    assert!(s.scene_offer().is_err());
    s.execute("mask.new", json!({"vertices":[[0,0],[12,0],[12,10],[0,10]],"closed":true})).unwrap();
    let scene = s.scene_offer().unwrap();
    let (_, frames, _) = particles::stage(&scene, &e, &|| false).unwrap();
    assert_eq!(frames[0].particles.len(), 4);
    for &([x, y], _, _) in &frames[0].particles {
        assert!((14.0..26.0).contains(&x) && (35.0..45.0).contains(&y));
    }
    s.state.selected_vertices.clear();
    assert!(s.enable_scene(&scene).is_err());
    let over = fixture(Command::Emitter(Emitter { burst: 257, rate: 0, lifetime: 1, ..Default::default() }));
    assert!(over.scene_offer().is_err());
}

#[test]
fn stretched_reflected_source_maps_controls_once_and_preserves_open_handles() {
    use craft_plugin_review::art::{Affine, Art, Knot, Origin, SCHEMA_ID, Subpath};
    let mut s = fixture(Command::Art { fit: true });
    s.state.selected_layers.truncate(1);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reflected.json");
    let mut first = Knot::from_relative([3., 6.], [2., -4.], [-1., 8.]);
    first.smooth = true;
    let source = Art {
        schema: SCHEMA_ID.into(),
        origin: Origin::PhotoCraft,
        canvas: [64, 256],
        to_canvas: Affine([-1., 0., 0., 1., 30., 12.]),
        subpaths: vec![Subpath { closed: false, knots: vec![first, Knot::from_relative([5., 7.], [0.; 2], [4., 2.])] }],
    };
    std::fs::write(&path, source.write().unwrap()).unwrap();
    let (p, v) = transfer(&s, &path, false);
    assert!(v.summary.contains("1 smooth"));
    s.apply_scene(p, v).unwrap();
    let t = s.scene_target().unwrap();
    let uid = art::layer(&t).unwrap().props.sub("masks").unwrap().children[0].uid();
    let vertices = [crate::VertexRef { layer: t.layer, mask: uid, index: 0 }];
    let exported = art::selected(&t, &vertices, &|| false).unwrap().mapped(Affine::IDENTITY).unwrap();
    assert!(!exported[0].closed);
    assert_eq!(exported[0].knots[0].anchor, [54., 9.]);
    assert_eq!(exported[0].knots[0].tangents(), [[-4., -2.], [2., 4.]]);
    assert_eq!(exported[0].knots[1].tangents()[1], [-8., 1.]);
}

#[test]
fn new_project_retires_scene_tickets_before_adoption() {
    let mut s = fixture(Command::Rig(rig::Rig::default()));
    let (permission, preview) = proposal(&s);
    s.execute("file.newProject", json!({})).unwrap();
    assert!(preview.ticket.is_cancelled());
    assert!(s.apply_scene(permission, preview).is_err());
    assert!(s.plugin_review_status().is_none());
}

#[test]
fn identical_scene_replacement_requires_new_review_before_enable() {
    let mut s = fixture(Command::Rig(rig::Rig::default()));
    let old = s.scene_offer().unwrap();
    let bytes = old.offer.tool.pack().unwrap();
    s.plugin_review_import(&bytes).unwrap();
    assert!(s.check_scene(&old, None).is_err());
    assert!(s.enable_scene(&old).is_err());
    let current = s.scene_offer().unwrap();
    assert!(s.check_scene(&current, None).is_ok());
}

#[test]
fn mask_round_trip_retires_art_and_mask_emitter_selection() {
    use craft_plugin_review::field::emitter::{Emitter, Geometry};
    for command in [Command::Art { fit: false }, Command::Emitter(Emitter { geometry: Geometry::Mask, burst: 4, rate: 0, lifetime: 2, ..Default::default() })] {
        let mut s = fixture(command);
        s.state.selected_layers.truncate(1);
        s.execute("mask.new", json!({"vertices":[[0,0],[12,0],[12,10],[0,10]],"closed":true})).unwrap();
        let scene = s.scene_offer().unwrap();
        let v = s.state.selected_vertices[0].clone();
        for index in [0, v.index] {
            s.execute("mask.selectVertices", json!({"vertices":[{"layer":v.layer.0, "mask":v.mask, "index":index}]})).unwrap();
        }
        assert_eq!(s.state.selected_vertices, scene.vertices);
        assert!(s.check_scene(&scene, None).is_err());
        assert!(s.scene_offer().is_ok());
    }
}

#[test]
fn surface_requires_advanced_3d_and_round_trips_without_an_anchor_layer() {
    use craft_plugin_review::field::surfaces::Surface;
    let mut s = fixture(Command::Surface(Surface::WaveSheet { cells: [8, 4], cycles: [2, 1], amplitude: 0.2, phase: 0. }));
    s.state.selected_layers.clear();
    let cid = s.active_comp_id().unwrap();
    Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().renderer = effectcraft_project::Renderer::Classic3D;
    assert!(s.scene_offer().is_err());
    Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().renderer = effectcraft_project::Renderer::Advanced3D;
    let before = s.project.clone();
    let (permission, preview) = proposal(&s);
    assert!(Arc::ptr_eq(&before, &s.project));
    assert_ne!(preview.frames[0].lines, preview.frames[2].lines);
    s.apply_scene(permission, preview).unwrap();
    let reopened = Project::from_json(&s.project.to_file_json().unwrap()).unwrap();
    let layer = &reopened.comp(cid).unwrap().layers[0];
    assert!(layer.switches.three_d);
    let LayerSource::Mesh { geometry } = &layer.source else { panic!() };
    assert_eq!((geometry.vertices().len(), geometry.triangles().len()), (45, 64));
    assert!(layer.props.prop("geometryOptions/depth").is_some());
    assert!(s.undo());
    assert_eq!(before.comp(cid), s.active_comp());
}

#[test]
fn particle_motion_is_grant_bound_and_scrubs_the_same_native_bake() {
    use craft_plugin_review::field::emitter::Emitter;
    let source = Emitter { burst: 1, rate: 2, duration: 61, lifetime: 60, ..Default::default() };
    let mut s = fixture(Command::Emitter(source));
    let before = s.project.clone();
    let scene = s.scene_offer().unwrap();
    let defaults = scene.particle_defaults().unwrap();
    let motion = ParticleMotion { seed: u32::MAX, acceleration: [-1., 2.], drag: 0. };
    assert!(s.enable_particles(&scene, ParticleMotion { drag: f32::NAN, ..motion }).is_err());
    let bake = |s: &Session, p: &Permission| {
        let (tx, rx) = std::sync::mpsc::channel();
        let job = s
            .preview_scene(p, move || {
                let _ = tx.send(());
            })
            .unwrap();
        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        job.poll().unwrap().unwrap()
    };
    let p = s.enable_particles(&scene, defaults).unwrap();
    let original = bake(&s, &p);
    let reference = original.frames()[40].particles.clone();
    p.cancel();
    assert!(s.apply_scene(p, original).is_err());
    let p = s.enable_particles(&scene, motion).unwrap();
    let older = bake(&s, &p);
    let current = bake(&s, &p);
    assert!(older.ticket.is_cancelled());
    assert_eq!(scene.particle_event_ticks(&current), vec![0, 60, 120]);
    for i in [60, 0, 119, 59, 120, 60] {
        assert_eq!(current.frames()[i].particles, older.frames()[i].particles);
    }
    assert!(s.apply_scene(p, older).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
    let reset = s.enable_particles(&scene, defaults).unwrap();
    let restored = bake(&s, &reset);
    assert_eq!(restored.frames()[40].particles, reference);
    assert_ne!(restored.frames()[0].particles, current.frames()[0].particles);
    assert!(s.apply_scene(reset, current).is_err());
    let p = s.enable_particles(&scene, motion).unwrap();
    let staged = bake(&s, &p);
    let expected = staged.frames()[40].particles[0].0;
    s.apply_scene(p, staged).unwrap();
    let comp = s.active_comp().unwrap();
    assert!(comp.layers.iter().skip(1).eq(before.comp(scene.target.comp).unwrap().layers.iter()));
    let group = comp.layers[0].props.sub("contents").unwrap().children[0].as_group().unwrap();
    assert_eq!(group.prop("transform/position").unwrap().value_at(Tick::from_units(40, 120)), Value::Vec2(expected));
    assert!(s.undo());
    assert_eq!(before.comp(scene.target.comp), s.active_comp());
}

#[test]
fn refused_scene_preview_invalidates_the_previous_ticket_and_spares_other_bytes() {
    let mut s = fixture(Command::Rig(rig::Rig::default()));
    let mut tool = s.scene_offer().unwrap().offer.tool;
    // Keep deliberate worker failures private to this test's digest.
    tool.id = "studio.example.previewhealth".into();
    let digest = s.plugin_review_import(&tool.pack().unwrap()).unwrap().digest;
    let before = s.project.clone();
    let (p, previous) = proposal(&s);
    let wait = std::time::Duration::from_secs(10);
    // Exercise SDK refusal without pinning its exact strike threshold.
    for _ in 0..16 {
        let (tx, rx) = std::sync::mpsc::channel();
        let Ok(task) = PreviewTask::<()>::start_reviewed(
            &digest,
            |_| panic!("simulated preview failure"),
            move || {
                let _ = tx.send(());
            },
        ) else {
            break;
        };
        rx.recv_timeout(wait).unwrap();
        assert!(task.poll().unwrap().is_err());
    }
    assert!(s.preview_scene(&p, || {}).is_err());
    assert!(s.apply_scene(p, previous).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));

    tool.title = "Revised Scene".into();
    assert_ne!(s.plugin_review_import(&tool.pack().unwrap()).unwrap().digest, digest);
    let p = s.enable_scene(&s.scene_offer().unwrap()).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let task = s
        .preview_scene(&p, move || {
            let _ = tx.send(());
        })
        .unwrap();
    rx.recv_timeout(wait).unwrap();
    let current = task.poll().unwrap().unwrap();
    assert!(Arc::ptr_eq(&before, &s.project));
    s.apply_scene(p, current).unwrap();
    assert!(s.undo());
    assert!(s.project.same_content(&before));
}
