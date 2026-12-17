//! The retired app plugin paths stay retired, and plugin packages are only reviewed, through the
//! shared Craft plugin kit (`craft-plugin-review`).

use craft_plugin_review::SDK_PIN;
use craft_plugin_review::glow::{Package, SCHEMA_ID};
use effectcraft_keyframe::Value as Param;
use effectcraft_project::{GroupKind, LayerId};
use serde_json::json;

use crate::commands::plugin_review::LayerLook;
use crate::{EngineError, Session};

#[test]
fn a_reviewed_package_is_display_data_and_never_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let package = Package::encode("a.a", [0, 1, 0], SDK_PIN, &["exact"]).unwrap();
    let good = dir.path().join("good.pkg");
    std::fs::write(&good, package.bytes()).unwrap();
    let broken = dir.path().join("broken.pkg");
    std::fs::write(&broken, b"not a package").unwrap();

    let mut s = Session::default();
    assert!(s.execute("plugin.review.status", json!({})).unwrap()["status"].is_null());
    assert!(s.execute("plugin.review.compare", json!({"line": "x"})).is_err(), "nothing to compare yet");

    let r = s.execute("plugin.review.import", json!({"path": good.to_string_lossy()})).unwrap();
    assert_eq!(r["status"]["id"], "a.a", "{r}");
    assert_eq!((&r["status"]["enabled"], &r["enabled"]), (&json!(false), &json!(false)), "{r}");
    let line = format!("{} {SCHEMA_ID}", package.digest());
    let r = s.execute("plugin.review.compare", json!({"line": line})).unwrap();
    assert_eq!(r["status"]["comparison"], "Match", "{r}");
    assert_eq!(s.plugin_review_status().map(|st| st.enabled), Some(false));

    // A failed import retires the previous review instead of leaving it beside the error.
    assert!(s.execute("plugin.review.import", json!({"path": broken.to_string_lossy()})).is_err());
    assert!(s.plugin_review_status().is_none());
    s.plugin_review_import(package.bytes()).unwrap();
    s.execute("plugin.review.clear", json!({})).unwrap();
    assert!(s.plugin_review_status().is_none());
    // Reviewing installs nothing and opens no effect.
    assert!(crate::effects::find("a.a").is_none());
}

#[test]
fn a_changed_library_file_retires_the_layer_grant_before_rereading() {
    use craft_plugin_review::{library::Catalog, reference::Reference};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("layer.craftplugin");
    std::fs::write(&path, Reference::Beacon.bundled()).unwrap();
    let catalog = Catalog::scan(dir.path(), || false).unwrap();
    let entry = catalog.entries.first().unwrap();
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Main","width":64,"height":64,"duration":1,"frameRate":30})).unwrap();
    let id = s.execute("layer.newSolid", json!({"color":"#808080"})).unwrap()["layer"].as_u64().unwrap();
    s.state.selected_layers = vec![LayerId(id)];
    assert!(!s.plugin_review_entry(entry).unwrap().enabled);
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let look = LayerLook::from_grant(&offer, &grant);
    let queued = s.plugin_layer_job(&grant, &look, 32).unwrap();
    std::fs::write(&path, Reference::Grade.bundled()).unwrap();
    assert!(s.plugin_review_entry(entry).is_err());
    assert!(s.plugin_review_status().is_none());
    assert!(queued(Default::default()).is_err());
    assert!(s.plugin_layer_apply(grant, &look).is_err());
    // The picker retains the original file even without a library refresh.
    std::fs::write(&path, Reference::Beacon.bundled()).unwrap();
    s.plugin_review_import_file(&path).unwrap();
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let look = LayerLook::from_grant(&offer, &grant);
    s.plugin_layer_preview(&grant, &look, 32).unwrap();
    std::fs::write(&path, Reference::Grade.bundled()).unwrap();
    assert!(s.plugin_layer_apply(grant, &look).is_err());
    assert_eq!(beacons(&s, id), 0);
}

#[test]
fn missing_import_arguments_and_failed_file_opens_discard_the_review() {
    let mut s = Session::default();
    s.plugin_review_import_bundled_beacon().unwrap();
    assert!(s.execute("plugin.review.import", json!({})).is_err());
    assert!(s.plugin_review_status().is_none());
    s.plugin_review_import_bundled_beacon().unwrap();
    let dir = tempfile::tempdir().unwrap();
    assert!(s.plugin_review_import_file(&dir.path().join("missing.craftplugin")).is_err());
    assert!(s.plugin_review_status().is_none());
}

#[test]
fn retired_plugin_commands_have_no_fallback() {
    let mut s = Session::default();
    for id in [
        "effect.plugins.list",
        "effect.plugins.load",
        "effect.plugins.install",
        "effect.helpers.scan",
        "effect.helpers.load",
        "library.list",
        "library.install",
        "library.preview",
        "library.loadInstalled",
        "file.installScriptUIPanel",
        "file.runStartupScripts",
        "file.runShutdownScripts",
    ] {
        assert!(matches!(s.execute(id, json!({})), Err(EngineError::UnknownCommand(_))), "{id} still runs");
    }
    // No plugin command grants, enables or runs anything: besides review, only the dialog opens.
    let plugin: Vec<&str> = crate::commands::command_specs().iter().map(|c| c.id).filter(|id| id.starts_with("plugin.")).collect();
    assert!(plugin.iter().all(|id| id.starts_with("plugin.review.") || *id == "plugin.package.open"), "{plugin:?}");
}

/// An effect a retired plug-in system added stays in the project as it was: inert, listed as
/// missing, and not applicable again.
#[test]
fn a_saved_retired_plugin_effect_stays_inert_and_is_reported() {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name": "Main", "width": 64, "height": 64, "frameRate": 30, "duration": 1})).unwrap();
    let lid = s.execute("layer.newSolid", json!({"color": "#ff0000", "width": 64, "height": 64})).unwrap()["layer"].as_u64().unwrap();
    s.execute("effect.apply", json!({"layers": [lid], "effect": "ec.blur.gaussian"})).unwrap();
    let cid = s.active_comp_id().unwrap();
    let retired = "org.example.posterize";
    let g = std::sync::Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layer_mut(LayerId(lid)).unwrap().props.group_mut("effects/#1").unwrap();
    g.kind = GroupKind::Effect { effect: retired.into() };

    let r = s.execute("file.findMissing", json!({"what": "effects"})).unwrap();
    assert_eq!(r["effects"], json!([{"comp": cid.0, "layer": lid, "effect": retired}]), "{r}");
    assert!(s.execute("effect.apply", json!({"layers": [lid], "effect": retired})).is_err());
    let kept = s.active_comp().unwrap().layer(LayerId(lid)).unwrap().effects().unwrap().groups().count();
    assert_eq!(kept, 1, "the saved occurrence stays");
}

fn beacons(s: &Session, lid: u64) -> usize {
    let layer = s.active_comp().unwrap().layer(LayerId(lid)).unwrap();
    layer.effects().unwrap().groups().filter(|g| g.match_id == crate::effects::beacon::ID).count()
}

/// Beacon is added only through a fresh grant for one layer: never by `effect.apply`, never with
/// a grant made before the selection or the reviewed package changed. The preview leaves the
/// project as it was, and Apply is one undo step.
#[test]
fn beacon_needs_a_fresh_grant_for_one_layer() {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name": "Main", "width": 64, "height": 64, "frameRate": 30, "duration": 1})).unwrap();
    let lid = s.execute("layer.newSolid", json!({"color": "#808080", "width": 64, "height": 64})).unwrap()["layer"].as_u64().unwrap();
    let other = s.execute("layer.newSolid", json!({"color": "#404040", "width": 64, "height": 64})).unwrap()["layer"].as_u64().unwrap();
    for name in ["Beacon", crate::effects::beacon::ID] {
        assert!(s.execute("effect.apply", json!({"layers": [lid], "effect": name})).is_err(), "{name} applied without consent");
    }
    assert!(crate::effects::all().iter().all(|e| e.id != crate::effects::beacon::ID), "menus offer Beacon");
    assert!(s.plugin_layer_offer().is_err(), "nothing reviewed yet");
    s.state.selected_layers = vec![LayerId(lid)];
    s.plugin_review_import_bundled_beacon().unwrap();
    let offer = s.plugin_layer_offer().unwrap();
    assert!(!offer.status.enabled, "offered switched off");

    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    s.execute("layer.select", json!({"layers":[other]})).unwrap();
    s.execute("layer.select", json!({"layers":[lid]})).unwrap();
    assert!(s.plugin_layer_check(&grant).is_err());
    assert!(s.plugin_layer_enable(&offer, false).is_err());
    let grant = s.plugin_layer_enable(&s.plugin_layer_offer().unwrap(), false).unwrap();
    let look = LayerLook::new(s.plugin_layer_check(&grant).unwrap());
    let before = s.project.clone();
    s.state.selected_layers = vec![LayerId(lid), LayerId(other)];
    assert!(s.plugin_layer_enable(&s.plugin_layer_offer().unwrap(), false).is_err(), "two layers are not one target");
    assert!(s.plugin_layer_apply(grant, &look).is_err(), "selection changed");
    assert!(std::sync::Arc::ptr_eq(&before, &s.project), "a stale grant changes nothing");

    s.state.selected_layers = vec![LayerId(lid)];
    let grant = s.plugin_layer_enable(&s.plugin_layer_offer().unwrap(), false).unwrap();
    s.plugin_review_import_bundled_beacon().unwrap();
    assert!(s.plugin_layer_apply(grant, &look).is_err(), "a re-import invalidates the grant");

    let grant = s.plugin_layer_enable(&s.plugin_layer_offer().unwrap(), false).unwrap();
    let frame = s.plugin_layer_preview(&grant, &look, 32).unwrap();
    assert!(frame.width > 0 && frame.width <= 32, "a small private preview");
    assert!(std::sync::Arc::ptr_eq(&before, &s.project), "the preview leaves the project as it was");
    let steps = s.history.undo.len();
    s.plugin_layer_apply(grant, &look).unwrap();
    assert_eq!((s.history.undo.len(), beacons(&s, lid)), (steps + 1, 1), "one Beacon in one undo step");
    assert!(s.undo());
    assert_eq!(beacons(&s, lid), 0);
}

/// A camera Formation reads the active camera only after the user chose it at Enable, lands in
/// front of that camera even when it looks away from the composition center, groups under one
/// null and is one undo step. Moving the camera afterwards makes the grant stale.
#[test]
fn camera_formation_lands_in_front_of_the_bound_camera() {
    use effectcraft_geom::Vec3;
    use effectcraft_project::LayerSource;
    let mut s = Session::default();
    s.execute("comp.new", json!({"name": "Main", "width": 64, "height": 48, "frameRate": 30, "duration": 1})).unwrap();
    s.execute("comp.renderer", json!({"renderer": "advanced3d"})).unwrap();
    let cam = s.execute("layer.newCamera", json!({"position": [32, 24, -300], "poi": [600, 24, -300]})).unwrap()["layer"].as_u64().unwrap();
    let lid = s.execute("layer.newSolid", json!({"color": "#808080", "width": 64, "height": 48})).unwrap()["layer"].as_u64().unwrap();
    s.state.selected_layers = vec![LayerId(lid)];
    s.plugin_review_import_bundled_formation().unwrap();
    let offer = s.plugin_layer_offer().unwrap();
    assert!(offer.camera().is_some_and(|c| c.is_ok()), "the active camera is offered");

    let grant = s.plugin_layer_enable(&offer, true).unwrap();
    s.execute("prop.set", json!({"layer": cam, "path": "transform/position", "value": [40, 24, -300]})).unwrap();
    assert!(s.plugin_layer_check(&grant).is_err(), "a moved camera is a different target");

    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, true).unwrap();
    assert!(grant.uses_camera());
    let mut look = LayerLook::from_offer(&offer);
    look.solids.group = true;
    let steps = s.history.undo.len();
    s.plugin_layer_apply(grant, &look).unwrap();
    assert_eq!(s.history.undo.len(), steps + 1, "one undo step");

    let cid = s.active_comp_id().unwrap();
    let comp = s.active_comp().unwrap();
    let ctx = effectcraft_render::EvalCtx::new(&s.project, cid, comp, s.time());
    let camera = effectcraft_render::three_d::active_camera(&ctx);
    let rigs = comp.layers.iter().filter(|l| matches!(l.source, LayerSource::Null)).count();
    let solids: Vec<_> = comp.layers.iter().filter(|l| matches!(l.source, LayerSource::Primitive { .. })).collect();
    assert_eq!(rigs, 1, "one group null");
    assert!(!solids.is_empty() && solids.iter().all(|l| l.parent.is_some()), "the solids hang from the null");
    for layer in solids {
        let center = ctx.world_matrix(layer).apply(Vec3::ZERO);
        assert!(camera.depth(center) > 0.0, "{} is behind the camera", layer.name);
        let p = camera.project(64.0, 48.0, center).unwrap();
        assert!((-32.0..=96.0).contains(&p.x) && (-24.0..=72.0).contains(&p.y), "{} is out of view at {p:?}", layer.name);
    }
    assert!(s.undo());
    assert!(s.active_comp().unwrap().layers.iter().all(|l| !matches!(l.source, LayerSource::Primitive { .. } | LayerSource::Null)));
}

/// Inspecting another frame and rendering the original for comparison stay private and inside
/// the layer's span, and Beacon's light lands where the preview maps it.
#[test]
fn beacon_previews_other_frames_and_the_original_privately() {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name": "Main", "width": 64, "height": 64, "frameRate": 30, "duration": 1})).unwrap();
    let lid = s.execute("layer.newSolid", json!({"color": "#808080", "width": 32, "height": 32})).unwrap()["layer"].as_u64().unwrap();
    s.state.selected_layers = vec![LayerId(lid)];
    s.plugin_review_import_bundled_beacon().unwrap();
    let grant = s.plugin_layer_enable(&s.plugin_layer_offer().unwrap(), false).unwrap();
    let span = s.plugin_layer_frames(&grant).unwrap();
    assert!(span.count > 1, "a one-second layer has several frames");
    let before = s.project.clone();
    let mut look = LayerLook::new(s.plugin_layer_check(&grant).unwrap());
    look.preview_frame = Some(span.count - 1);
    let frame = s.plugin_layer_job(&grant, &look, 32).unwrap()(Default::default()).unwrap();
    assert_eq!(frame.frame, look.preview_frame, "the image says which frame it shows");
    let light = frame.light.expect("Beacon maps its light onto the frame");
    let at = light.to_comp(look.light).unwrap();
    let back = light.to_fraction(at).unwrap();
    assert!((back[0] - look.light[0]).abs() < 1e-6 && (back[1] - look.light[1]).abs() < 1e-6, "{back:?}");
    let original = s.plugin_layer_original_job(&grant, &look, 32).unwrap()(Default::default()).unwrap();
    assert!(original.light.is_none() && original.image.width == frame.image.width);
    look.preview_frame = Some(span.count);
    assert!(s.plugin_layer_job(&grant, &look, 32).is_err(), "outside the visible span");
    look.preview_frame = Some(0);
    look.preview_pose = Some(0);
    assert!(s.plugin_layer_job(&grant, &look, 32).is_err(), "a pose and a frame at once");
    assert!(std::sync::Arc::ptr_eq(&before, &s.project), "previews leave the project as it was");
}

#[test]
fn changed_render_inputs_cancel_both_queued_frames_even_after_restoring_preferences() {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Main","width":64,"height":64,"frameRate":30,"duration":1})).unwrap();
    let id = s.execute("layer.newSolid", json!({"color":"#808080","width":64,"height":64})).unwrap()["layer"].as_u64().unwrap();
    s.state.selected_layers = vec![LayerId(id)];
    s.plugin_review_import_bundled_beacon().unwrap();
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let look = LayerLook::from_grant(&offer, &grant);
    let edited = s.plugin_layer_job(&grant, &look, 32).unwrap();
    let original = s.plugin_layer_original_job(&grant, &look, 32).unwrap();
    let nested = s.prefs.general.switches_affect_nested_comps;
    s.prefs.general.switches_affect_nested_comps = !nested;
    assert!(s.plugin_layer_check(&grant).is_err());
    s.prefs.general.switches_affect_nested_comps = nested;
    assert!(edited(Default::default()).is_err());
    assert!(original(Default::default()).is_err());
    assert!(s.plugin_layer_apply(grant, &look).is_err());
    assert_eq!(beacons(&s, id), 0);
}

/// Previews of one grant reuse its kept layer pixels without changing what they show: a repeat
/// or a return to earlier controls renders the same frame as the first render, a changed control
/// still changes it, a stopped render returns nothing, and a stale grant starts no render.
#[test]
fn beacon_previews_reuse_kept_layers_with_the_same_pixels() {
    use crate::commands::plugin_review::Settings;
    let mut s = Session::default();
    s.execute("comp.new", json!({"name": "Main", "width": 64, "height": 64, "frameRate": 30, "duration": 1})).unwrap();
    s.execute("layer.newSolid", json!({"color": "#204060", "width": 64, "height": 64})).unwrap();
    let lid = s.execute("layer.newSolid", json!({"color": "#808080", "width": 32, "height": 32})).unwrap()["layer"].as_u64().unwrap();
    s.state.selected_layers = vec![LayerId(lid)];
    s.plugin_review_import_bundled_beacon().unwrap();
    let grant = s.plugin_layer_enable(&s.plugin_layer_offer().unwrap(), false).unwrap();
    let look = LayerLook::new(s.plugin_layer_check(&grant).unwrap());
    let render = |look: &LayerLook| s.plugin_layer_job(&grant, look, 32).unwrap()(Default::default()).unwrap().image;
    let first = render(&look);
    assert_eq!(render(&look), first, "a repeat shows the same frame");
    let mut dimmer = look.clone();
    if let Settings::Beacon { intensity, .. } = &mut dimmer.settings {
        *intensity *= 0.25;
    }
    assert_ne!(render(&dimmer), first, "a changed control changes the frame");
    assert_eq!(render(&look), first, "returning to the controls shows the first frame again");
    let original = s.plugin_layer_original_job(&grant, &look, 32).unwrap()(Default::default()).unwrap().image;
    assert_eq!(s.plugin_layer_original_job(&grant, &look, 32).unwrap()(Default::default()).unwrap().image, original);
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    assert!(s.plugin_layer_job(&grant, &look, 32).unwrap()(stop).is_err(), "a stopped render returns no frame");
    s.execute("layer.newSolid", json!({"color": "#ffffff", "width": 8, "height": 8})).unwrap();
    s.state.selected_layers = vec![LayerId(lid)];
    assert!(s.plugin_layer_job(&grant, &look, 32).is_err(), "an edit makes the grant stale");
}

/// Native geometry choices change the generated primitives, not the reviewed package: rings with
/// per-solid variation land in one undo step, round detail shares one budget, and solids that
/// would each be keyed are limited unless a group null carries the motion.
#[test]
fn formation_geometry_varies_natively_within_its_budgets() {
    use crate::commands::plugin_review::{Form, Solid, SolidLook, motion_refusal};
    use craft_plugin_review::recipe::Formation;
    use effectcraft_project::{LayerSource, PrimitiveKind};
    let mut s = Session::default();
    s.execute("comp.new", json!({"name": "Main", "width": 64, "height": 48, "frameRate": 30, "duration": 1})).unwrap();
    s.execute("comp.renderer", json!({"renderer": "advanced3d"})).unwrap();
    let lid = s.execute("layer.newSolid", json!({"color": "#808080", "width": 64, "height": 48})).unwrap()["layer"].as_u64().unwrap();
    s.state.selected_layers = vec![LayerId(lid)];
    s.plugin_review_import_bundled_formation().unwrap();
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let mut look = LayerLook::from_grant(&offer, &grant);
    look.solids.form = Form::Ring;
    look.solids.variation = 1.0;
    look.solids.seed = 7;
    let steps = s.history.undo.len();
    s.plugin_layer_apply(grant, &look).unwrap();
    assert_eq!(s.history.undo.len(), steps + 1, "one undo step");
    let comp = s.active_comp().unwrap();
    let rings: Vec<_> = comp.layers.iter().filter(|l| matches!(l.source, LayerSource::Primitive { kind: PrimitiveKind::Torus })).collect();
    assert!(rings.len() > 1, "every solid became a ring");
    let expected = rings.len();
    let scales: Vec<_> = rings.iter().map(|l| l.props.prop("transform/scale").unwrap().value.clone()).collect();
    assert!(scales.windows(2).any(|w| w[0] != w[1]), "variation gives solids their own proportions");
    assert!(rings.iter().all(|l| l.props.prop("transform/scale").unwrap().keys.is_empty()), "variation adds no keys");
    assert!(s.undo());
    assert!(s.active_comp().unwrap().layers.iter().all(|l| !matches!(l.source, LayerSource::Primitive { .. })));

    s.state.selected_layers = vec![LayerId(lid)];
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let mut look = LayerLook::from_grant(&offer, &grant);
    look.solids.form = Form::Solid(Solid::Cone);
    s.plugin_layer_apply(grant, &look).unwrap();
    let cones = s.active_comp().unwrap().layers.iter().filter(|l| matches!(l.source, LayerSource::Primitive { kind: PrimitiveKind::Cone })).count();
    assert_eq!(cones, expected);
    assert!(s.undo());

    let round = SolidLook::DEFAULT;
    assert!(round.max_smoothness(Solid::Sphere, Formation::LIMIT) < round.max_smoothness(Solid::Sphere, 24), "more solids get fewer facets each");
    let crowd = Formation { count: Formation::MOTION_LIMIT + 1, ..Formation::default() };
    assert!(motion_refusal(&crowd, false, false, false).is_none(), "a static crowd is fine");
    assert!(motion_refusal(&crowd, true, false, true).is_some(), "an animated crowd is refused");
    assert!(motion_refusal(&crowd, false, true, false).is_some(), "an ungrouped follow keys every solid");
    assert!(motion_refusal(&crowd, false, true, true).is_none(), "a group null carries the follow");
}

/// Links join consecutive solids with native cylinders whose length spans the gap between their
/// centers, count against the shared facet budget, land with the solids in one undo step and
/// refuse moving placements whose keys would pass the limit.
#[test]
fn formation_links_join_solids_within_their_budgets() {
    use crate::commands::plugin_review::{KEY_BUDGET, Links, Solid, SolidLook};
    use craft_plugin_review::recipe::Formation;
    use effectcraft_project::{LayerSource, PrimitiveKind};
    let mut s = Session::default();
    s.execute("comp.new", json!({"name": "Main", "width": 64, "height": 48, "frameRate": 30, "duration": 1})).unwrap();
    s.execute("comp.renderer", json!({"renderer": "advanced3d"})).unwrap();
    let lid = s.execute("layer.newSolid", json!({"color": "#808080", "width": 64, "height": 48})).unwrap()["layer"].as_u64().unwrap();
    s.state.selected_layers = vec![LayerId(lid)];
    s.plugin_review_import_bundled_formation().unwrap();
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let mut look = LayerLook::from_grant(&offer, &grant);
    look.solids.links = Links::Open;
    let steps = s.history.undo.len();
    s.plugin_layer_apply(grant, &look).unwrap();
    assert_eq!(s.history.undo.len(), steps + 1, "solids and links land in one undo step");
    let comp = s.active_comp().unwrap();
    let is_link = |l: &effectcraft_project::Layer| l.name.starts_with("Formation Link");
    let solids: Vec<_> = comp.layers.iter().filter(|l| matches!(l.source, LayerSource::Primitive { .. }) && !is_link(l)).collect();
    let links: Vec<_> = comp.layers.iter().filter(|l| is_link(l)).collect();
    assert!(links.iter().all(|l| matches!(l.source, LayerSource::Primitive { kind: PrimitiveKind::Cylinder })), "links are native cylinders");
    assert!(solids.len() > 2 && links.len() + 1 == solids.len(), "an open path joins each neighbouring pair once");
    let at = |l: &effectcraft_project::Layer, path: &str| l.props.prop(path).unwrap().value.clone();
    let center = |l: &effectcraft_project::Layer| match at(l, "transform/position") {
        Param::Vec3(v) => effectcraft_geom::Vec3::from(v),
        other => panic!("{other:?}"),
    };
    let mut ordered = solids.clone();
    ordered.sort_by_key(|l| l.name.clone());
    let gap = (center(ordered[1]) - center(ordered[0])).length();
    let first = links.iter().find(|l| l.name.ends_with("01")).unwrap();
    let Param::Scalar(height) = at(first, "geometryOptions/height") else { panic!() };
    assert!(gap > 0.0 && (height - gap).abs() < 1e-6 * gap.max(1.0), "the first link spans the first gap: {height} vs {gap}");
    assert!(s.undo());
    assert!(s.active_comp().unwrap().layers.iter().all(|l| !matches!(l.source, LayerSource::Primitive { .. })));

    let plain = SolidLook::DEFAULT;
    let linked = SolidLook { links: Links::Closed, ..SolidLook::DEFAULT };
    assert!(linked.max_smoothness(Solid::Sphere, 24) <= plain.max_smoothness(Solid::Sphere, 24), "links share the facet budget");
    let moving = linked.budget(Solid::Sphere, Formation::MOTION_LIMIT, true, false);
    assert!(moving.keys > KEY_BUDGET, "moving solids at the motion limit cannot also be linked");
    assert!(plain.budget(Solid::Sphere, Formation::MOTION_LIMIT, true, false).keys <= KEY_BUDGET, "unlinked moving solids stay inside the key budget");
}

#[test]
fn reopening_in_place_keeps_native_edits_and_retires_both_queued_frames() {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Main","width":64,"height":64,"frameRate":30,"duration":1})).unwrap();
    let id = s.execute("layer.newSolid", json!({"color":"#808080","width":64,"height":64})).unwrap()["layer"].as_u64().unwrap();
    s.state.selected_layers = vec![LayerId(id)];
    s.plugin_review_import_bundled_beacon().unwrap();
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let look = LayerLook::from_grant(&offer, &grant);
    s.plugin_layer_apply(grant, &look).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.ecproj");
    s.execute("file.saveAs", json!({"path":path})).unwrap();
    s.state.selected_layers = vec![LayerId(id)];
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let edited = s.plugin_layer_job(&grant, &look, 32).unwrap();
    let original = s.plugin_layer_original_job(&grant, &look, 32).unwrap();
    assert!(s.execute("file.open", json!({"path":dir.path().join("missing.ecproj")})).is_err());
    assert!(s.plugin_review_status().is_some());
    s.execute("file.open", json!({"path":path})).unwrap();
    assert!(s.plugin_review_status().is_none());
    assert_eq!(beacons(&s, id), 1);
    assert!(edited(Default::default()).is_err());
    assert!(original(Default::default()).is_err());
    assert!(s.plugin_layer_apply(grant, &look).is_err());
}

fn reopen_reviewed_project(s: &mut Session) -> Session {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.ecproj");
    s.execute("file.saveAs", json!({"path": path})).unwrap();
    let mut reopened = Session::default();
    reopened.execute("file.open", json!({"path": path})).unwrap();
    assert!(reopened.plugin_review_status().is_none());
    assert_eq!(*reopened.project, *s.project);
    reopened
}

fn mesh_session(count: u8, moving: bool) -> Session {
    use craft_plugin_review::{
        Settings,
        recipe::{Formation, Recipe, Simulation},
    };
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Mesh","width":128,"height":96,"frameRate":24,"duration":2})).unwrap();
    s.execute("comp.renderer", json!({"renderer":"advanced3d"})).unwrap();
    s.execute("layer.newCamera", json!({"position":[64,48,-200],"poi":[64,48,0]})).unwrap();
    let anchor = s.execute("layer.newSolid", json!({"color":"#505050","width":128,"height":96})).unwrap()["layer"].as_u64().unwrap();
    s.state.selected_layers = vec![LayerId(anchor)];
    let layout = Formation { count, size: 0.22, ..Default::default() };
    let mut recipe = Recipe::new("org.example.mesh", [1, 0, 0], Settings::Formation(layout)).unwrap();
    if moving {
        recipe.simulation = Some(Simulation { pin_first: true, tether: 0.65, ..Default::default() });
    }
    s.plugin_review_import(&recipe.pack().unwrap()).unwrap();
    s
}

const QUAD: &str = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n";

#[test]
fn formation_mesh_camera_preview_and_simulation_survive_source_removal() {
    use effectcraft_project::LayerSource;
    let mut s = mesh_session(4, true);
    let before = s.project.clone();
    let steps = s.history.undo.len();
    let mut offer = s.plugin_layer_offer().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("panel.OBJ");
    std::fs::write(&file, format!("{QUAD}f 1 2 3 4\n")).unwrap();
    offer.choose_mesh_file(&file).unwrap();
    assert_eq!(offer.mesh_counts(), Some((4, 2)));
    drop(dir);
    let grant = s.plugin_layer_enable(&offer, true).unwrap();
    offer.clear_mesh();
    let look = LayerLook::from_grant(&offer, &grant);
    let original = s.plugin_layer_original_job(&grant, &look, 128).unwrap()(Default::default()).unwrap();
    let preview = s.plugin_layer_preview(&grant, &look, 128).unwrap();
    assert_ne!(original.image.data, preview.data);
    assert!(std::sync::Arc::ptr_eq(&s.project, &before));
    s.plugin_layer_apply(grant, &look).unwrap();
    assert_eq!(s.history.undo.len(), steps + 1);
    let meshes: Vec<_> = s.active_comp().unwrap().layers.iter().filter(|l| matches!(l.source, LayerSource::Mesh { .. })).collect();
    assert_eq!(meshes.len(), 4);
    assert!(meshes.iter().any(|l| !l.props.prop("transform/position").unwrap().keys.is_empty()));
    let render = |session: &Session| session.render_rgba8(session.active_comp_id().unwrap(), Default::default(), 0).unwrap().2;
    let applied = render(&s);
    assert!(s.undo());
    assert_eq!(*s.project, *before);
    assert_ne!(render(&s), applied);
    assert!(s.redo());
    s.plugin_review_clear();
    let reopened = reopen_reviewed_project(&mut s);
    assert_eq!(render(&reopened), applied);
}

#[test]
fn formation_mesh_fit_moves_floor_contact_without_resizing_the_baked_mesh() {
    use effectcraft_project::LayerSource;
    use std::sync::{Arc, atomic::AtomicBool};
    let mut s = mesh_session(4, true);
    let before = s.project.clone();
    let steps = s.history.undo.len();
    let mut offer = s.plugin_layer_offer().unwrap();
    offer.choose_mesh(format!("{QUAD}f 1 2 3 4\n").as_bytes()).unwrap();
    let grant = s.plugin_layer_enable(&offer, true).unwrap();
    let mut look = LayerLook::from_grant(&offer, &grant);
    look.preview_pose = Some(0);
    look.solids.stretch = [2.0, 1.0, 1.0];
    let original = s.plugin_layer_preview(&grant, &look, 128).unwrap();
    look.solids.fit_mesh_collisions = true;
    let job = s.plugin_layer_job(&grant, &look, 128).unwrap();
    assert!(job(Arc::new(AtomicBool::new(true))).is_err());
    let fitted = s.plugin_layer_preview(&grant, &look, 128).unwrap();
    assert_ne!(original.data, fitted.data);
    assert!(Arc::ptr_eq(&s.project, &before));
    s.plugin_layer_apply(grant, &look).unwrap();
    assert_eq!(s.history.undo.len(), steps + 1);
    let comp = s.active_comp().unwrap();
    let second = comp.layers.iter().filter(|l| matches!(l.source, LayerSource::Mesh { .. })).nth(1).unwrap();
    let position = second.props.prop("transform/position").unwrap();
    assert!(position.keys.len() > 1);
    let middle = position.keys[position.keys.len() / 2].time;
    let Param::Vec3([_, y, _]) = position.value else { panic!() };
    let Param::Scalar(width) = second.props.prop("geometryOptions/width").unwrap().value else { panic!() };
    assert_eq!(second.props.prop("transform/scale").unwrap().value, Param::Vec3([200.0, 100.0, 100.0]));
    let span = width / 0.22;
    assert!((span - 96.0).abs() < 1e-4);
    assert!((y + width * 0.5 * 5.0_f64.sqrt() - (48.0 + 0.44 * span)).abs() < 1e-4);
    assert!(s.undo());
    assert_eq!(*s.project, *before);
    assert!(s.redo());
    s.plugin_review_clear();
    let reopened = reopen_reviewed_project(&mut s);
    let render = |session: &Session| session.render_rgba8(session.active_comp_id().unwrap(), middle, 0).unwrap().2;
    assert_eq!(render(&reopened), render(&s));
}

#[test]
fn formation_mesh_fit_rejects_missing_inputs_and_pinned_floor_overlap_atomically() {
    for (mesh, physics) in [(false, true), (true, false), (true, true)] {
        let mut s = mesh_session(4, physics);
        let before = s.project.clone();
        let steps = s.history.undo.len();
        let mut offer = s.plugin_layer_offer().unwrap();
        if mesh {
            offer.choose_mesh(format!("{QUAD}f 1 2 3 4\n").as_bytes()).unwrap();
        }
        let grant = s.plugin_layer_enable(&offer, false).unwrap();
        let mut look = LayerLook::from_grant(&offer, &grant);
        look.solids.fit_mesh_collisions = true;
        look.solids.stretch = [4.0; 3];
        assert!(s.plugin_layer_preview(&grant, &look, 128).is_err());
        assert!(s.plugin_layer_apply(grant, &look).is_err());
        assert_eq!(s.history.undo.len(), steps);
        assert_eq!(*s.project, *before);
    }
}

#[test]
fn formation_mesh_bounds_referenced_vertices_across_copies() {
    let s = mesh_session(32, false);
    let mut offer = s.plugin_layer_offer().unwrap();
    let triangle = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf -3 -2 -1\n";
    offer.choose_mesh(triangle.repeat(1024).as_bytes()).unwrap();
    assert!(offer.choose_mesh(triangle.repeat(1025).as_bytes()).is_err());
    assert_eq!(offer.mesh_counts(), Some((3072, 1024)));
}

#[test]
fn formation_mesh_refuses_excess_cost_and_stale_or_changed_grants() {
    use crate::commands::plugin_review::{Form, Links};
    let mut s = mesh_session(12, false);
    let before = s.project.clone();
    let mut offer = s.plugin_layer_offer().unwrap();
    assert!(offer.choose_mesh(b"mtllib external.mtl\n").is_err());
    assert!(offer.choose_mesh(&vec![b' '; craft_plugin_review::geometry::Mesh::MAX_BYTES + 1]).is_err());
    let face = "f 1 2 3 4\n";
    assert!(offer.choose_mesh(format!("{QUAD}{}", face.repeat(2049)).as_bytes()).is_err());
    assert_eq!(offer.mesh_counts(), None);
    offer.choose_mesh(format!("{QUAD}{}", face.repeat(2048)).as_bytes()).unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let mut look = LayerLook::from_grant(&offer, &grant);
    look.solids.links = Links::Open;
    assert!(s.plugin_layer_job(&grant, &look, 64).is_err());
    look.solids.links = Links::None;
    let queued = s.plugin_layer_job(&grant, &look, 64).unwrap();
    look.solids.form = Form::Mesh(1);
    assert!(s.plugin_layer_job(&grant, &look, 64).is_err());
    let look = LayerLook::from_grant(&offer, &grant);
    s.state.selected_layers.clear();
    assert!(s.plugin_layer_check(&grant).is_err());
    assert!(queued(Default::default()).is_err());
    assert!(s.plugin_layer_apply(grant, &look).is_err());
    assert!(std::sync::Arc::ptr_eq(&before, &s.project));
}

#[test]
fn simulated_formation_is_private_until_baked_and_reopens_as_native_tracks() {
    use craft_plugin_review::{
        Settings,
        recipe::{Formation, Recipe, Simulation},
    };
    use effectcraft_project::LayerSource;
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Chain","width":128,"height":96,"frameRate":24,"duration":2})).unwrap();
    s.execute("comp.renderer", json!({"renderer":"advanced3d"})).unwrap();
    let anchor = s.execute("layer.newSolid", json!({"color":"#505050","width":128,"height":96})).unwrap()["layer"].as_u64().unwrap();
    s.state.selected_layers = vec![LayerId(anchor)];
    let layout = Formation { count: 4, ..Default::default() };
    let mut recipe = Recipe::new("org.example.chain", [1, 0, 0], Settings::Formation(layout)).unwrap();
    recipe.simulation = Some(Simulation { pin_first: true, tether: 0.65, ..Default::default() });
    let bytes = recipe.pack().unwrap();
    assert!(!s.plugin_review_import(&bytes).unwrap().enabled);
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let look = LayerLook::from_grant(&offer, &grant);
    let before = s.project.clone();
    let steps = s.history.undo.len();
    let job = s.plugin_layer_job(&grant, &look, 128).unwrap();
    job(Default::default()).unwrap();
    assert!(std::sync::Arc::ptr_eq(&s.project, &before));
    s.plugin_layer_apply(grant, &look).unwrap();
    assert_eq!(s.history.undo.len(), steps + 1);
    let comp = s.active_comp().unwrap();
    let tracks: Vec<_> = comp
        .layers
        .iter()
        .filter(|layer| matches!(layer.source, LayerSource::Primitive { .. }))
        .map(|layer| layer.props.prop("transform/position").unwrap().keys.len())
        .collect();
    assert_eq!(tracks.len(), 4);
    assert_eq!(tracks.iter().filter(|&&count| count == 0).count(), 1, "only the pinned body is static");
    assert!(tracks.iter().all(|&n| n <= Formation::SAMPLES as usize));
    assert!(s.undo());
    assert_eq!(*s.project, *before);
    assert!(s.redo());
    s.plugin_review_clear();
    reopen_reviewed_project(&mut s);
}

#[test]
fn reviewed_optics_preserves_pixels_across_preview_redo_and_reopen() {
    for version in [1, 4, 5, 6, 7] {
        review_optics(version);
    }
}
fn review_optics(version: u8) {
    use craft_plugin_review::{
        Settings,
        recipe::{
            Recipe,
            optics::{Optics, Pass},
        },
    };
    let mut s = Session::default();
    s.execute("comp.new", json!({"name": "Light", "width": 128, "height": 80, "frameRate": 24, "duration": 2})).unwrap();
    let lid = s.execute("layer.newSolid", json!({"color": "#8099bf", "width": 128, "height": 80})).unwrap()["layer"].as_u64().unwrap();
    s.state.selected_layers = vec![LayerId(lid)];
    let comp = s.state.active_comp.unwrap();
    let render = |s: &Session| s.render_rgba8(comp, Default::default(), 0).unwrap().2;
    let original = render(&s);
    let mut recipe = Recipe::new("org.example.optics", [1, 0, 0], Settings::Grade { contrast: 1.0, saturation: 1.0, strength: 0.75 }).unwrap();
    recipe.optics = Some(Optics {
        version,
        passes: if version == 7 {
            vec![Pass::Aperture { radius: 8, threshold: 0.1, knee: 0.01, gain: 1.2, tint: [1.0, 0.75, 0.3], blades: 5, angle: 23., aspect: 0.7 }]
        } else if version == 6 {
            vec![
                Pass::Contour {
                    threshold: 0.05,
                    softness: 0.1,
                    gain: 1.4,
                    colors: [[1., 0.1, 0.], [0.1, 1., 0.2], [0.2, 0.3, 1.]],
                    vertical: true,
                    alpha_edges: false,
                    background: 0.45,
                },
                Pass::Bloom { radius: 3, threshold: 0., knee: 0., gain: 0.7, tint: [1.; 3] },
            ]
        } else if version == 5 {
            vec![Pass::Lens { bend: 0.16, fringe: 0.31, shade: 0.4 }, Pass::Grain { amount: 0.02, chroma: 0.3, cell: 3, seed: 132 }]
        } else if version == 4 {
            vec![Pass::Diffusion { radius: 8, threshold: 0.2, knee: 0.01, gain: 1.2, tint: [1.0, 0.75, 0.3], perceptual: true }]
        } else {
            vec![
                Pass::Bloom { radius: 5, threshold: 0.15, knee: 0.1, gain: 0.6, tint: [1.0, 0.5, 0.15] },
                Pass::Crt { pitch: 4, scan: 0.35, grille: 0.1, split: 1 },
            ]
        },
    });
    let bytes = recipe.pack().unwrap();
    assert!(!s.plugin_review_import(&bytes).unwrap().enabled);
    let steps = s.history.undo.len();
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let look = LayerLook::from_grant(&offer, &grant);
    let stopped = s.plugin_layer_job(&grant, &look, 128).unwrap();
    grant.cancel();
    assert!(stopped(Default::default()).is_err());
    assert!(s.plugin_layer_apply(grant, &look).is_err());
    assert!(render(&s) == original);
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let mut look = LayerLook::from_grant(&offer, &grant);
    look.compare_gpu = LayerLook::GPU_COMPARISON;
    let frame = s.plugin_layer_job(&grant, &look, 128).unwrap()(Default::default()).unwrap();
    let preview = frame.image.to_rgba8_over(s.active_comp().unwrap().background);
    assert!(preview != original);
    assert!(render(&s) == original);
    s.plugin_layer_apply(grant, &look).unwrap();
    assert_eq!(s.history.undo.len(), steps + 1);
    assert!(render(&s) == preview);
    assert!(s.undo());
    assert!(render(&s) == original);
    assert!(s.redo());
    s.plugin_review_clear();
    assert!(render(&s) == preview);
    let reopened = reopen_reviewed_project(&mut s);
    assert!(render(&reopened) == preview);
    if version == 4 || version == 7 {
        for (time, value) in [(0., 0.), (1., 1.2)] {
            s.execute("prop.addKey", json!({"layer":lid, "path":"effects/#1/glow1Gain","time":time,"value":value})).unwrap();
        }
        let dark = render(&s);
        assert!(dark != preview);
        let saved = reopen_reviewed_project(&mut s);
        assert!(render(&saved) == dark);
        let end = saved.active_comp().unwrap().frame_rate.tick_of(24);
        assert!(saved.render_rgba8(comp, end, 0).unwrap().2 == preview);
    }
}

#[test]
fn motion_animators_survive_without_the_reviewed_package() {
    use crate::commands::plugin_review::MotionUnits;
    use craft_plugin_review::{
        Settings,
        recipe::{Motion, Recipe},
    };
    let recipe =
        Recipe::new("org.example.type", [1, 0, 0], Settings::Motion(Motion { text_only: true, stagger: 0.4, travel: [0.1, 0.0], fade: true })).unwrap();
    for (units, count) in [(MotionUnits::Characters, 5), (MotionUnits::Words, 2)] {
        let mut s = Session::default();
        s.execute("comp.new", json!({"name":"Title","width":320,"height":180,"frameRate":24,"duration":2})).unwrap();
        let lid = LayerId(s.execute("layer.newText", json!({"text":"Hi Sun","size":36})).unwrap()["layer"].as_u64().unwrap());
        s.state.selected_layers = vec![lid];
        let animators = |s: &Session| s.active_comp().unwrap().layer(lid).unwrap().props.group("text/animators").unwrap().groups().count();
        s.plugin_review_import(&recipe.pack().unwrap()).unwrap();
        let offer = s.plugin_motion_offer(units).unwrap();
        let grant = s.plugin_layer_enable(&offer, false).unwrap();
        let look = LayerLook::from_grant(&offer, &grant);
        let steps = s.history.undo.len();
        s.plugin_layer_preview(&grant, &look, 160).unwrap();
        assert_eq!(animators(&s), 0);
        s.plugin_layer_apply(grant, &look).unwrap();
        assert_eq!(s.history.undo.len(), steps + 1);
        assert_eq!(animators(&s), count);
        assert!(s.undo());
        assert_eq!(animators(&s), 0);
        assert!(s.redo());
        s.plugin_review_clear();
        assert_eq!(animators(&reopen_reviewed_project(&mut s)), count);
    }
}

#[test]
fn simulated_pivots_are_granted_in_order_and_reopen_as_native_keys() {
    use craft_plugin_review::{
        Settings,
        recipe::{Motion, Recipe, Simulation},
    };
    let mut recipe =
        Recipe::new("org.example.chain", [1, 0, 0], Settings::Motion(Motion { text_only: false, travel: [0., 0.], fade: false, stagger: 0. })).unwrap();
    recipe.simulation = Some(Simulation { version: 2, layer_radius: Some(0.055), pin_first: true, tether: 0.8, ..Default::default() });
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Pivots","width":320,"height":180,"frameRate":24,"duration":2})).unwrap();
    let mut ids = Vec::new();
    for x in [90, 140, 190] {
        let id = s.execute("layer.newSolid", json!({"color":"#42aaff","width":20,"height":20})).unwrap()["layer"].as_u64().unwrap();
        s.execute("prop.set", json!({"layer":id,"path":"transform/position","value":[x,64,0]})).unwrap();
        ids.push(LayerId(id));
    }
    let counts = |s: &Session| {
        ids.iter().map(|&id| s.active_comp().unwrap().layer(id).unwrap().props.prop("transform/position").unwrap().keys.len()).collect::<Vec<_>>()
    };
    s.state.selected_layers = ids.clone();
    s.plugin_review_import(&recipe.pack().unwrap()).unwrap();
    let offer = s.plugin_layer_offer().unwrap();
    assert!(offer.required.layer_contacts);
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let look = LayerLook::from_grant(&offer, &grant);
    s.state.selected_layers.reverse();
    assert!(s.plugin_layer_apply(grant, &look).is_err());
    s.state.selected_layers = ids.clone();
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let look = LayerLook::from_grant(&offer, &grant);
    let steps = s.history.undo.len();
    s.plugin_layer_preview(&grant, &look, 160).unwrap();
    assert_eq!(counts(&s), [0, 0, 0]);
    s.plugin_layer_apply(grant, &look).unwrap();
    assert_eq!(s.history.undo.len(), steps + 1);
    assert_eq!(counts(&s), [0, 33, 33]);
    assert!(s.undo());
    assert_eq!(counts(&s), [0, 0, 0]);
    assert!(s.redo());
    s.plugin_review_clear();
    assert_eq!(counts(&reopen_reviewed_project(&mut s)), [0, 33, 33]);
}

fn timing_bytes(mode: craft_plugin_review::recipe::TimingMode, frames: i16) -> Vec<u8> {
    use craft_plugin_review::{
        Settings,
        recipe::{Recipe, Timing},
    };
    Recipe::new("org.example.timing", [1, 0, 0], Settings::Timing(Timing { mode, frames, reverse: false })).unwrap().pack().unwrap()
}

#[test]
fn timing_preserves_selected_layer_durations_and_unselected_times() {
    use craft_plugin_review::recipe::TimingMode::*;
    for mode in [Shift, Sequence, TrimIn, TrimOut] {
        let mut s = Session::default();
        s.execute("comp.new", json!({"width":80,"height":80,"frameRate":30,"duration":5})).unwrap();
        let cid = s.active_comp_id().unwrap();
        let mut ids = Vec::new();
        for _ in 0..3 {
            let id = LayerId(s.execute("layer.newSolid", json!({"color":"#7290aa"})).unwrap()["layer"].as_u64().unwrap());
            let comp = std::sync::Arc::make_mut(&mut s.project).comp_mut(cid).unwrap();
            comp.layer_mut(id).unwrap().out_point = comp.frame_rate.tick_of(30);
            ids.push(id);
        }
        s.state.selected_layers = ids[..2].to_vec();
        s.plugin_review_import(&timing_bytes(mode, 6)).unwrap();
        let offer = s.plugin_layer_offer().unwrap();
        let grant = s.plugin_layer_enable(&offer, false).unwrap();
        let look = LayerLook::from_grant(&offer, &grant);
        let before = s.project.clone();
        let steps = s.history.undo.len();
        assert_eq!(s.plugin_layer_frames(&grant).unwrap().count, 150);
        let mut later = look.clone();
        later.preview_frame = Some(42);
        let frame = s.plugin_layer_job(&grant, &later, 80).unwrap()(Default::default()).unwrap();
        assert_eq!(frame.frame, Some(42));
        assert_eq!(frame.report.len(), 3);
        assert_eq!(*s.project, *before);
        s.plugin_layer_apply(grant, &look).unwrap();
        assert_eq!(s.history.undo.len(), steps + 1);
        let comp = s.active_comp().unwrap();
        let span = |index: usize| {
            let l = comp.layer(ids[index]).unwrap();
            [l.start_time, l.in_point, l.out_point].map(|t| comp.frame_rate.frame_at(t))
        };
        assert_eq!(span(0), [0, 0, 30]);
        assert_eq!(
            span(1),
            match mode {
                Shift => [6, 6, 36],
                Sequence => [36, 36, 66],
                TrimIn => [0, 6, 30],
                TrimOut => [0, 0, 24],
                _ => unreachable!(),
            }
        );
        assert_eq!(span(2), [0, 0, 30]);
        assert!(s.undo());
        assert_eq!(*s.project, *before);
        assert!(s.redo());
        reopen_reviewed_project(&mut s);
    }
}

fn timing_fixture() -> (Session, Vec<crate::KeyRef>) {
    let (mut s, layer, prop) = super::setup();
    let layer = LayerId(layer);
    let keys = s
        .active_comp()
        .unwrap()
        .layer(layer)
        .unwrap()
        .props
        .find(prop)
        .unwrap()
        .keys
        .iter()
        .map(|k| crate::KeyRef { layer, prop, time: k.time })
        .collect::<Vec<_>>();
    s.state.selected_layers = vec![layer];
    s.state.selected_keys = keys.clone();
    (s, keys)
}

#[test]
fn timing_checks_key_order_refuses_collisions_and_transfers_only_one_attribute() {
    use craft_plugin_review::recipe::TimingMode::*;
    for mode in [MoveKeys, Ease, CopyEase, CopyValue] {
        let (mut s, keys) = timing_fixture();
        if mode == CopyEase {
            s.state.selected_keys = vec![keys[0]];
            s.execute_checked("keys.easyEase", json!({})).unwrap();
            s.state.selected_keys = keys.clone();
        }
        s.plugin_review_import(&timing_bytes(mode, if mode == MoveKeys { 12 } else { 0 })).unwrap();
        let offer = s.plugin_layer_offer().unwrap();
        let grant = s.plugin_layer_enable(&offer, false).unwrap();
        let look = LayerLook::from_grant(&offer, &grant);
        let before = s.project.clone();
        s.state.selected_keys.reverse();
        assert!(s.plugin_layer_apply(grant, &look).is_err());
        assert_eq!(*s.project, *before);
        s.state.selected_keys = keys.clone();
        let offer = s.plugin_layer_offer().unwrap();
        let grant = s.plugin_layer_enable(&offer, false).unwrap();
        let look = LayerLook::from_grant(&offer, &grant);
        let steps = s.history.undo.len();
        assert_eq!(s.plugin_layer_job(&grant, &look, 64).unwrap()(Default::default()).unwrap().report.len(), 4);
        assert_eq!(*s.project, *before);
        s.plugin_layer_apply(grant, &look).unwrap();
        assert_eq!(s.history.undo.len(), steps + 1);
        let comp = s.active_comp().unwrap();
        let track = &comp.layer(keys[0].layer).unwrap().props.find(keys[0].prop).unwrap().keys;
        assert_eq!(track.len(), 3);
        for (i, key) in track.iter().enumerate() {
            assert_eq!(key.time, keys[i].time + comp.frame_rate.tick_of(if mode == MoveKeys { 6 * i as i64 } else { 0 }));
            assert_eq!(key.value.as_f64(), if mode == CopyValue { 0. } else { 25. * i as f64 });
            if matches!(mode, Ease | CopyEase) {
                assert_eq!(key.in_interp, effectcraft_keyframe::Interp::Bezier);
            }
        }
        assert!(s.undo());
        assert_eq!(*s.project, *before);
        assert!(s.redo());
        reopen_reviewed_project(&mut s);
    }
    let (mut s, keys) = timing_fixture();
    s.state.selected_keys = vec![keys[0]];
    s.plugin_review_import(&timing_bytes(MoveKeys, 30)).unwrap();
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let look = LayerLook::from_grant(&offer, &grant);
    let before = s.project.clone();
    assert!(s.plugin_layer_apply(grant, &look).unwrap_err().contains("merge or cross"));
    assert_eq!(*s.project, *before);
}

// Only the kit's pinned, compiled-in template list participates. These tests
// never enumerate local packages or grant access to an editor session.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn plugin_review_covers_every_effectcraft_template() {
    use craft_plugin_review::{Settings, Template, recipe::TimingMode};
    let mut count = 0;
    for entry in Template::search("", Some("EffectCraft")) {
        let name = entry.template.name;
        let recipe = entry.template.create("org.example.fixture").unwrap().recipe().unwrap();
        eprintln!("EffectCraft fixture {name}");
        let mut s = match &recipe.settings {
            Settings::Timing(t) if t.mode.keys() => {
                let (mut s, keys) = timing_fixture();
                if t.mode == TimingMode::CopyEase {
                    s.state.selected_keys = vec![keys[0]];
                    s.execute_checked("keys.easyEase", json!({})).unwrap();
                    s.state.selected_keys = keys;
                }
                s
            }
            settings => {
                let mut s = Session::default();
                s.execute("comp.new", json!({"width":320,"height":180,"frameRate":24,"duration":6})).unwrap();
                if matches!(settings, Settings::Formation(_)) {
                    s.execute("comp.renderer", json!({"renderer":"advanced3d"})).unwrap();
                }
                let ids = if matches!(settings,Settings::Motion(m) if m.text_only) {
                    let text = s.execute("layer.newText", json!({"text":"Hi Sun","size":36})).unwrap();
                    vec![LayerId(text["layer"].as_u64().unwrap())]
                } else {
                    let mut ids = Vec::new();
                    let multiple = matches!(settings, Settings::Motion(_) | Settings::Timing(_));
                    for x in if multiple { vec![90, 140, 190] } else { vec![160] } {
                        let id = LayerId(s.execute("layer.newSolid", json!({"color":"#7999cc","width":64,"height":48})).unwrap()["layer"].as_u64().unwrap());
                        s.execute("prop.set", json!({"layer":id.0,"path":"transform/position","value":[x,64,0]})).unwrap();
                        if matches!(settings, Settings::Timing(_)) {
                            let cid = s.active_comp_id().unwrap();
                            let comp = std::sync::Arc::make_mut(&mut s.project).comp_mut(cid).unwrap();
                            comp.layer_mut(id).unwrap().out_point = comp.frame_rate.tick_of(32);
                        }
                        ids.push(id);
                    }
                    ids
                };
                s.state.selected_layers = ids;
                s
            }
        };
        let before = s.project.clone();
        let steps = s.history.undo.len();
        let bytes = recipe.pack().unwrap();
        assert!(!s.plugin_review_import(&bytes).unwrap().enabled);
        let offer = s.plugin_layer_offer().unwrap();
        let grant = s.plugin_layer_enable(&offer, false).unwrap();
        let look = LayerLook::from_grant(&offer, &grant);
        let job = s.plugin_layer_job(&grant, &look, 96).unwrap();
        grant.cancel();
        assert!(job(Default::default()).is_err(), "{name}");
        assert!(s.plugin_layer_apply(grant, &look).is_err(), "{name}");
        assert_eq!(steps, s.history.undo.len());
        assert!(std::sync::Arc::ptr_eq(&before, &s.project));
        let offer = s.plugin_layer_offer().unwrap();
        let grant = s.plugin_layer_enable(&offer, false).unwrap();
        let look = LayerLook::from_grant(&offer, &grant);
        s.plugin_layer_preview(&grant, &look, 96).unwrap_or_else(|e| panic!("{name} preview: {e}"));
        assert!(std::sync::Arc::ptr_eq(&before, &s.project));
        s.plugin_layer_apply(grant, &look).unwrap_or_else(|e| panic!("{name} apply: {e}"));
        assert_eq!(s.history.undo.len(), steps + 1, "{name}");
        let after = s.project.clone();
        assert!(*before != *after, "{name}");
        assert!(s.undo() && *s.project == *before, "{name}");
        assert!(s.redo() && *s.project == *after, "{name}");
        s.plugin_review_clear();
        reopen_reviewed_project(&mut s);
        count += 1;
    }
    eprintln!("EffectCraft completed {count} author fixtures");
    assert!(count >= 81);
}

#[test]
fn formation_floor_report_tracks_only_scrubbed_mesh_physics_without_editing() {
    let mut s = mesh_session(4, true);
    let before = s.project.clone();
    let mut offer = s.plugin_layer_offer().unwrap();
    offer.choose_mesh(format!("{QUAD}f 1 2 3 4\n").as_bytes()).unwrap();
    let grant = s.plugin_layer_enable(&offer, true).unwrap();
    let mut look = LayerLook::from_grant(&offer, &grant);
    let report = |look: &LayerLook| s.plugin_layer_job(&grant, look, 64).unwrap()(Default::default()).unwrap().report;
    assert!(report(&look).is_empty());
    look.preview_pose = Some(0);
    look.solids.stretch = [2.0, 1.0, 1.0];
    let initial = report(&look);
    assert_eq!(initial.len(), 6);
    assert!(initial[2].starts_with("Mesh 01 (pinned)"));
    look.solids.fit_mesh_collisions = true;
    let fitted = report(&look);
    assert!(fitted[3].contains("sphere touch · at sphere contact gap"));
    assert_ne!(initial[3], fitted[3]);
    look.preview_pose = Some(LayerLook::POSES - 1);
    let end = report(&look);
    assert!(end[0].contains(&format!("pose {}", LayerLook::POSES - 1)));
    assert_eq!(end[2], fitted[2]);
    assert!(std::sync::Arc::ptr_eq(&s.project, &before));
}

#[test]
fn mesh_floor_uses_the_rotated_quad_with_either_pair_proxy() {
    let mut s = mesh_session(4, true);
    let before = s.project.clone();
    let mut offer = s.plugin_layer_offer().unwrap();
    offer.choose_mesh(format!("{QUAD}f 1 2 3 4\n").as_bytes()).unwrap();
    let grant = s.plugin_layer_enable(&offer, true).unwrap();
    let mut look = LayerLook::from_grant(&offer, &grant);
    assert!(!look.solids.mesh_floor);
    look.solids.mesh_floor = true;
    look.solids.stretch = [2.0, 2.0, 1.0];
    look.preview_pose = Some(0);
    look.camera.face = false;
    assert!(s.plugin_layer_preview(&grant, &look, 64).is_err());
    look.camera.face = true;
    for fitted in [false, true] {
        look.solids.fit_mesh_collisions = fitted;
        let report = s.plugin_layer_job(&grant, &look, 64).unwrap()(Default::default()).unwrap().report;
        assert!(report[1].starts_with("0 penetrating · Mesh controls"));
        assert!(report[3].starts_with("Mesh 02 · touch"), "{report:?}");
    }
    assert!(std::sync::Arc::ptr_eq(&before, &s.project));
    s.plugin_layer_apply(grant, &look).unwrap();
    assert!(s.undo());
    assert_eq!(*s.project, *before);
}

#[test]
fn mesh_floor_refuses_missing_inputs_and_an_intersecting_anchor() {
    for (mesh, physics) in [(false, true), (true, false), (true, true)] {
        let mut s = mesh_session(4, physics);
        let before = s.project.clone();
        let mut offer = s.plugin_layer_offer().unwrap();
        if mesh {
            // At the first solid's 15° pitch, both Y and Z contribute to support.
            offer.choose_mesh(b"v 0 0 0\nv 0 1 0\nv 0 1 1\nv 0 0 1\nf 1 2 3 4\n").unwrap();
        }
        let grant = s.plugin_layer_enable(&offer, false).unwrap();
        let mut look = LayerLook::from_grant(&offer, &grant);
        look.solids.mesh_floor = true;
        look.solids.stretch = [4.0; 3];
        assert!(s.plugin_layer_preview(&grant, &look, 64).is_err());
        assert!(s.plugin_layer_apply(grant, &look).is_err());
        assert_eq!(*s.project, *before);
    }
}

#[test]
fn optical_strength_reuses_linear_passes_without_freezing_gain_or_timing() {
    use craft_plugin_review::{
        Settings,
        recipe::{
            Recipe,
            optics::{Optics, Pass},
        },
    };
    use effectcraft_time::Tick;
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Reuse","width":512,"height":512,"frameRate":24,"duration":2})).unwrap();
    let id = s.execute("layer.newSolid", json!({"color":"#406080","width":512,"height":512})).unwrap()["layer"].as_u64().unwrap();
    s.state.selected_layers = vec![LayerId(id)];
    let mut recipe = Recipe::new("org.example.animated", [1, 0, 0], Settings::Grade { contrast: 1., saturation: 1., strength: 0.25 }).unwrap();
    recipe.optics = Some(Optics {
        version: 4,
        passes: vec![Pass::Diffusion { radius: 13, threshold: 0.04, knee: 0.02, gain: 0.7, tint: [1., 0.8, 0.3], perceptual: false }],
    });
    s.plugin_review_import(&recipe.pack().unwrap()).unwrap();
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let look = LayerLook::from_grant(&offer, &grant);
    s.plugin_layer_apply(grant, &look).unwrap();
    for (t, value) in [(0., 22.), (1., 86.)] {
        s.execute("prop.addKey", json!({"layer":id,"path":"effects/#1/mix","time":t,"value":value})).unwrap();
    }
    let comp = s.active_comp_id().unwrap();
    let check = |s: &Session, t: f64| {
        let time = Tick::from_seconds_f64(t);
        let cached = s.render(comp, time, Default::default());
        let mut renderer = s.renderer(Default::default());
        renderer.cache = None;
        let direct = renderer.comp_frame(comp, time);
        assert!(cached.data.iter().zip(&direct.data).all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits)));
        cached.data[256 * 512 + 256]
    };
    let start = check(&s, 0.);
    let hits = s.layer_cache.stats().hits;
    let end = check(&s, 1.);
    assert_ne!(start, end);
    assert!(s.layer_cache.stats().hits > hits);
    s.execute("prop.set", json!({"layer":id,"path":"effects/#1/glow1Gain","value":0.2})).unwrap();
    assert_ne!(check(&s, 1.), end);
    assert!(s.undo());
    assert_eq!(check(&s, 1.), end);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn glidekeys_curve_matches_playback_and_survives_one_undo_redo_and_reopen() {
    use craft_plugin_review::{
        Template,
        easing::{Curve, Side, Velocity},
    };
    use effectcraft_keyframe::evaluate;
    let (mut s, keys) = timing_fixture();
    let comp = s.active_comp_id().unwrap();
    let time = s.active_comp().unwrap().frame_rate.tick_of(15);
    let render = |s: &Session| s.render_rgba8(comp, time, 0).unwrap().2;
    let original = render(&s);
    s.state.selected_keys = keys[..2].to_vec();
    let template = Template::search("GlideKeys", Some("EffectCraft")).find(|t| t.template.name == "GlideKeys").unwrap();
    let bytes = template.template.create("org.example.glide").unwrap().recipe().unwrap().pack().unwrap();
    s.plugin_review_import(&bytes).unwrap();
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let mut look = LayerLook::from_grant(&offer, &grant);
    let curve = Curve::default()
        .with_velocity(Side::Outgoing, Velocity { speed: 1.5, influence: 0.25 })
        .unwrap()
        .with_velocity(Side::Incoming, Velocity { speed: 0.25, influence: 0.5 })
        .unwrap();
    look.preview_frame = Some(15);
    let authored = s.plugin_layer_preview(&grant, &look, 64).unwrap();
    look.curve = Some(curve);
    let before = s.project.clone();
    let history = s.history.undo.len();
    let frame = s.plugin_layer_job(&grant, &look, 64).unwrap()(Default::default()).unwrap();
    let preview = frame.image.to_rgba8_over(s.active_comp().unwrap().background);
    assert!(preview != original);
    assert!(frame.image.data != authored.data);
    assert_eq!(*s.project, *before);
    s.plugin_layer_apply(grant, &look).unwrap();
    assert_eq!(s.history.undo.len(), history + 1);
    assert!(render(&s) == preview);
    let track = &s.active_comp().unwrap().layer(keys[0].layer).unwrap().props.find(keys[0].prop).unwrap().keys;
    let old = &before.comp(comp).unwrap().layer(keys[0].layer).unwrap().props.find(keys[0].prop).unwrap().keys;
    assert_eq!(track[0].in_interp, old[0].in_interp);
    assert_eq!(track[0].in_ease, old[0].in_ease);
    assert_eq!(track[2], old[2]);
    assert_eq!(track[0].out_ease[0].speed, 37.5);
    assert_eq!(track[1].in_ease[0].speed, 6.25);
    assert!((evaluate(track, time, false).unwrap().as_f64() - curve.sample(0.5).unwrap() * 25.).abs() < 1e-5);
    assert!(s.undo());
    assert_eq!(*s.project, *before);
    assert!(s.redo());
    s.plugin_review_clear();
    assert!(render(&reopen_reviewed_project(&mut s)) == preview);
}

#[test]
fn mixed_curve_uses_active_motion_path_and_signed_scale_components() {
    use craft_plugin_review::{
        easing::{Curve, Side, Velocity},
        recipe::TimingMode,
    };
    use effectcraft_keyframe::{Keyframe, spatial_segment_length};
    let (mut s, keys) = timing_fixture();
    let comp = s.active_comp_id().unwrap();
    let layer = keys[0].layer;
    let (a, b, c) = (keys[0].time, keys[1].time, keys[2].time);
    let (position, scale, length) = s
        .edit("Mixed tracks", None, |project, _| {
            let t = project.comp_mut(comp).unwrap().layer_mut(layer).unwrap().transform_mut().unwrap();
            let p = t.get_mut("position").unwrap();
            let position = p.uid;
            let mut first = Keyframe::new(a, Param::Vec3([0.; 3]));
            first.spatial_auto = false;
            first.spatial_out = [0., 80., 0.];
            let mut muted = Keyframe::new(b, Param::Vec3([500.; 3]));
            muted.muted = true;
            let last = Keyframe::new(c, Param::Vec3([50., 0., 0.]));
            let length = spatial_segment_length(&[first.clone(), last.clone()], 0);
            p.keys = vec![first, muted, last];
            let scale = t.get_mut("scale").unwrap();
            scale.keys = vec![Keyframe::new(a, Param::Vec3([100.; 3])), Keyframe::new(c, Param::Vec3([80., 120., 100.]))];
            Ok((position, scale.uid, length))
        })
        .unwrap();
    s.state.selected_keys = vec![keys[1], crate::KeyRef { layer, prop: position, time: a }, crate::KeyRef { layer, prop: scale, time: a }];
    s.plugin_review_import(&timing_bytes(TimingMode::Ease, 0)).unwrap();
    let offer = s.plugin_layer_offer().unwrap();
    let grant = s.plugin_layer_enable(&offer, false).unwrap();
    let mut look = LayerLook::from_grant(&offer, &grant);
    let curve = |speed| Curve::default().with_velocity(Side::Outgoing, Velocity { speed, influence: 0.25 }).unwrap();
    let before = s.project.clone();
    look.curve = Some(curve(-1.));
    assert!(s.plugin_layer_preview(&grant, &look, 64).is_err());
    assert_eq!(*s.project, *before);
    look.curve = Some(curve(1.));
    s.plugin_layer_preview(&grant, &look, 64).unwrap();
    s.plugin_layer_apply(grant, &look).unwrap();
    let props = &s.active_comp().unwrap().layer(layer).unwrap().props;
    let path = &props.find(position).unwrap().keys;
    assert!(length > 50.);
    assert!((path[0].out_ease[0].speed - length / 2.).abs() < 1e-8);
    assert_eq!(path[0].spatial_out, [0., 80., 0.]);
    assert!(path[1].muted);
    let speeds: Vec<_> = props.find(scale).unwrap().keys[0].out_ease.iter().map(|v| v.speed).collect();
    assert_eq!(speeds, [-10., 10., 0.]);
    assert!(s.undo());
    assert_eq!(*s.project, *before);
}

#[test]
fn curve_cannot_outlive_its_selection_or_override_other_timing_modes() {
    use craft_plugin_review::recipe::TimingMode;
    for mode in [TimingMode::Ease, TimingMode::CopyEase] {
        let (mut s, keys) = timing_fixture();
        s.plugin_review_import(&timing_bytes(mode, 0)).unwrap();
        let offer = s.plugin_layer_offer().unwrap();
        let grant = s.plugin_layer_enable(&offer, false).unwrap();
        let mut look = LayerLook::from_grant(&offer, &grant);
        look.curve = Some(Default::default());
        if mode == TimingMode::Ease {
            s.plugin_layer_preview(&grant, &look, 64).unwrap();
            let comp = s.active_comp_id().unwrap();
            s.edit("Lock layer", None, |p, _| {
                p.comp_mut(comp).unwrap().layer_mut(keys[0].layer).unwrap().switches.locked = true;
                Ok(())
            })
            .unwrap();
        }
        let before = s.project.clone();
        let history = s.history.undo.len();
        assert!(s.plugin_layer_apply(grant, &look).is_err());
        assert_eq!(*s.project, *before);
        assert_eq!(s.history.undo.len(), history);
    }
}
