use super::*;
use craft_plugin_review::card::Card;
use effectcraft_project::LayerId;
use serde_json::json;
use std::sync::Arc;

fn fixture(link: bool) -> (Session, ItemId, LayerId) {
    let mut session = Session::default();
    let comp = json!({"name":"Card","width":128,"height":96,"frameRate":30,"duration":2});
    session.execute("comp.new", comp.clone()).unwrap();
    let master = session.active_comp_id().unwrap();
    let layer = session.execute("layer.newText", json!({"text":"Original","size":12})).unwrap()["layer"].clone();
    session.execute("effect.apply", json!({"layer":layer,"effect":"Checkbox Control"})).unwrap();
    for path in ["text/sourceText", "text/sourceText", "effects/#1/checkbox"] {
        let control = session.execute("essential.addProperty", json!({"layer":layer,"path":path,"name":"Same"})).unwrap()["controls"][0].clone();
        if link && path.ends_with("checkbox") {
            session.execute("effect.apply", json!({"layer":layer,"effect":"Checkbox Control"})).unwrap();
            session.execute("essential.linkProperty", json!({"control":control,"layer":layer,"path":"effects/#2/checkbox"})).unwrap();
        }
    }
    session.execute("comp.new", comp).unwrap();
    let mut add = || LayerId(session.execute("layer.addItem", json!({"item":master.0})).unwrap()["layer"].as_u64().unwrap());
    let sibling = add();
    let selected = add();
    session.execute("layer.select", json!({"layers":[selected.0]})).unwrap();
    session.plugin_review_import(&Card::guest().pack().unwrap()).unwrap();
    (session, master, sibling)
}

fn grant(s: &Session) -> Permission {
    let instance = s.card_instance().unwrap();
    assert_eq!(instance.headlines.len(), 1);
    assert_eq!(instance.headlines[0].properties.len(), 2);
    let offer = s.plugin_review.card_offer().unwrap();
    let (h, b) = (instance.headlines[0].id, instance.badges[0].id);
    assert!(s.enable_card_instance(&offer, &instance, b, h).is_err());
    s.enable_card_instance(&offer, &instance, h, b).unwrap()
}

fn render(s: &Session, p: &Permission) -> Preview {
    let (tx, rx) = std::sync::mpsc::channel();
    let values = Values { headline: "Mira 東京".into(), badge: true };
    let task = s
        .preview_card_instance(p, &values, move || {
            let _ = tx.send(());
        })
        .unwrap();
    rx.recv().unwrap();
    task.poll().unwrap().unwrap()
}

#[test]
fn library_card_requires_fresh_consent_and_a_missing_file_invalidates_the_preview() {
    let (mut s, _, _) = fixture(false);
    let old = grant(&s);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("card.craftplugin");
    std::fs::write(&path, Card::guest().pack().unwrap()).unwrap();
    let catalog = craft_plugin_review::library::Catalog::scan(dir.path(), || false).unwrap();
    let entry = catalog.entries.first().unwrap();
    assert!(!s.plugin_review_entry(entry).unwrap().enabled);
    assert!(s.check_card_instance(&old).is_err());
    let current = grant(&s);
    let preview = render(&s, &current);
    let before = s.project.clone();
    std::fs::remove_file(&path).unwrap();
    // Apply must notice the missing source without a refresh or second import.
    assert!(s.apply_card_instance(current, preview).is_err());
    std::fs::write(&path, Card::guest().pack().unwrap()).unwrap();
    s.plugin_review_entry(entry).unwrap();
    let current = grant(&s);
    let preview = render(&s, &current);
    std::fs::remove_file(path).unwrap();
    assert!(s.plugin_review_entry(entry).is_err());
    assert!(s.plugin_review_status().is_none());
    assert!(s.apply_card_instance(current, preview).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
}

#[test]
fn replacing_the_project_interrupts_card_reads_and_rejects_finished_pixels() {
    let (mut s, _, _) = fixture(false);
    let p = grant(&s);
    let preview = render(&s, &p);
    let stop = Arc::new(std::sync::atomic::AtomicBool::default());
    let _request = p.grant.cancellation().for_request(stop.clone()).unwrap();
    s.replace_project((*s.project).clone(), None);
    assert!(stop.load(std::sync::atomic::Ordering::Acquire));
    assert!(s.apply_card_instance(p, preview).is_err());
}

#[test]
fn private_frame_and_one_native_history_step_survive_removal() {
    let (mut s, master, sibling) = fixture(false);
    let before = s.project.clone();
    let p = grant(&s);
    let current = s.active_comp_id().unwrap();
    let layer = p.binding.instance.target.layer;
    let preview = render(&s, &p);
    assert!(!preview.pixels.is_empty());
    assert!(Arc::ptr_eq(&before, &s.project));
    s.apply_card_instance(p, preview).unwrap();
    s.plugin_review_clear();
    let after = s.project.clone();
    assert_eq!(before.comp(master), after.comp(master));
    assert_eq!(before.comp(current).unwrap().layer(sibling), after.comp(current).unwrap().layer(sibling));
    let reopened = Project::from_json(&after.to_file_json().unwrap()).unwrap();
    let instance = reopened.comp(current).unwrap().layer(layer).unwrap();
    let overrides = essential::overridden(instance);
    assert_eq!(overrides.len(), 3);
    let values: Vec<_> = overrides.iter().map(|id| &instance.props.find(*id).unwrap().value).collect();
    assert_eq!(values.iter().filter(|v| matches!(v,Value::Text(t) if t.text=="Mira 東京")).count(), 2);
    assert!(values.contains(&&Value::Bool(true)));
    s.execute("edit.undo", json!({})).unwrap();
    assert!(s.project.same_content(&before));
    s.execute("edit.redo", json!({})).unwrap();
    assert!(s.project.same_content(&after));
}

#[test]
fn linked_badge_cannot_expand_the_review() {
    let (s, _, _) = fixture(true);
    assert!(s.card_instance().unwrap_err().contains("Also drives"));
}

#[test]
fn cancellation_reimport_and_selection_round_trip_expire_consent() {
    let (mut s, _, sibling) = fixture(false);
    assert_eq!(s.execute("plugin.review.offer", json!({})).unwrap()["enabled"], false);
    let before = s.project.clone();
    let p = grant(&s);
    let preview = render(&s, &p);
    let other = Values { headline: "Another".into(), badge: false };
    p.grant.propose(&s.plugin_review, &p.binding, &other).unwrap();
    assert!(s.apply_card_instance(p, preview).is_err());
    assert!(Arc::ptr_eq(&s.project, &before));
    let p = grant(&s);
    p.cancel();
    assert!(s.check_card_instance(&p).is_err());
    let p = grant(&s);
    s.plugin_review_import(&Card::guest().pack().unwrap()).unwrap();
    assert!(s.check_card_instance(&p).is_err());
    let p = grant(&s);
    let selected = p.binding.instance.target.layer;
    let preview = render(&s, &p);
    let before = s.project.clone();
    for id in [sibling, selected] {
        s.execute("layer.select", json!({"layers":[id.0]})).unwrap();
    }
    assert!(s.apply_card_instance(p, preview).is_err());
    assert!(s.project.same_content(&before));
}

#[test]
fn conflicting_mirror_cannot_be_silently_repaired() {
    let (mut s, _, _) = fixture(false);
    let instance = s.card_instance().unwrap();
    let mirror = instance.headlines[0].properties[1];
    let layer = Arc::make_mut(&mut s.project).comp_mut(instance.target.comp).unwrap().layer_mut(instance.target.layer).unwrap();
    let Value::Text(doc) = &mut layer.props.find_mut(mirror).unwrap().value else { panic!() };
    doc.set_text("Different");
    let p = grant(&s);
    let before = s.project.clone();
    assert!(p.binding.stage(&Values { headline: "Replace".into(), badge: true }).unwrap_err().contains("mirrors"));
    assert!(Arc::ptr_eq(&s.project, &before));
}

#[test]
fn locking_the_instance_then_undoing_cannot_revive_the_grant() {
    let (mut s, _, _) = fixture(false);
    let p = grant(&s);
    let target = &p.binding.instance.target;
    s.edit("Lock instance", None, |project, _| {
        project.comp_mut(target.comp).unwrap().layer_mut(target.layer).unwrap().switches.locked = true;
        Ok(())
    })
    .unwrap();
    assert!(s.card_instance().is_err());
    s.execute("edit.undo", json!({})).unwrap();
    assert!(s.card_instance().is_ok());
    assert!(s.check_card_instance(&p).is_err());
}

#[test]
fn unchanged_pair_creates_no_override() {
    let (s, _, _) = fixture(false);
    let p = grant(&s);
    let old = Values { headline: "Original".into(), badge: false };
    assert!(p.binding.stage(&old).unwrap_err().contains("already match"));
}

#[test]
fn identical_or_failed_replacement_retires_the_previous_frame() {
    for fail in [false, true] {
        let (mut s, _, _) = fixture(false);
        let before = s.project.clone();
        let p = grant(&s);
        let old = render(&s, &p);
        if fail {
            // Failure before proposing values must also supersede the old result.
            let saved = s.state.selected_layers.clone();
            s.state.selected_layers.clear();
            assert!(s.preview_card_instance(&p, old.request.values(), || {}).is_err());
            s.state.selected_layers = saved;
        } else {
            let _replacement = render(&s, &p);
        }
        assert!(s.apply_card_instance(p, old).is_err());
        assert!(Arc::ptr_eq(&before, &s.project));
    }
}
