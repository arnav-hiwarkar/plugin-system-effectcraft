//! The retired app plugin paths stay retired, and plugin packages are only reviewed, through the
//! shared Craft plugin kit (`craft-plugin-review`).

use craft_plugin_review::SDK_PIN;
use craft_plugin_review::glow::{Package, SCHEMA_ID};
use effectcraft_project::{GroupKind, LayerId};
use serde_json::json;

use crate::commands::plugin_review::BeaconLook;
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
    assert!(s.plugin_beacon_offer().is_err(), "nothing reviewed yet");
    s.state.selected_layers = vec![LayerId(lid)];
    s.plugin_review_import_bundled_beacon().unwrap();
    let offer = s.plugin_beacon_offer().unwrap();
    assert!(!offer.status.enabled, "offered switched off");

    let grant = s.plugin_beacon_enable(&offer).unwrap();
    s.execute("layer.select", json!({"layers":[other]})).unwrap();
    s.execute("layer.select", json!({"layers":[lid]})).unwrap();
    assert!(s.plugin_beacon_check(&grant).is_err());
    assert!(s.plugin_beacon_enable(&offer).is_err());
    let grant = s.plugin_beacon_enable(&s.plugin_beacon_offer().unwrap()).unwrap();
    let look = BeaconLook::new(s.plugin_beacon_check(&grant).unwrap());
    let before = s.project.clone();
    s.state.selected_layers = vec![LayerId(lid), LayerId(other)];
    assert!(s.plugin_beacon_enable(&s.plugin_beacon_offer().unwrap()).is_err(), "two layers are not one target");
    assert!(s.plugin_beacon_apply(grant, &look).is_err(), "selection changed");
    assert!(std::sync::Arc::ptr_eq(&before, &s.project), "a stale grant changes nothing");

    s.state.selected_layers = vec![LayerId(lid)];
    let grant = s.plugin_beacon_enable(&s.plugin_beacon_offer().unwrap()).unwrap();
    s.plugin_review_import_bundled_beacon().unwrap();
    assert!(s.plugin_beacon_apply(grant, &look).is_err(), "a re-import invalidates the grant");

    let grant = s.plugin_beacon_enable(&s.plugin_beacon_offer().unwrap()).unwrap();
    let frame = s.plugin_beacon_preview(&grant, &look, 32).unwrap();
    assert!(frame.width > 0 && frame.width <= 32, "a small private preview");
    assert!(std::sync::Arc::ptr_eq(&before, &s.project), "the preview leaves the project as it was");
    let steps = s.history.undo.len();
    s.plugin_beacon_apply(grant, &look).unwrap();
    assert_eq!((s.history.undo.len(), beacons(&s, lid)), (steps + 1, 1), "one Beacon in one undo step");
    assert!(s.undo());
    assert_eq!(beacons(&s, lid), 0);
}
