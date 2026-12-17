use super::super::beats::review;
use super::*;
use craft_plugin_review::{
    field::beats::Beats,
    library::{Catalog, Host, Route},
};

// Synthetic 120 BPM clicks in the stereo PCM16 format used by the cue fixture.
fn clicks() -> Vec<u8> {
    let mut bytes = wav();
    bytes.truncate(44);
    let size = 24_000u32 * 4;
    bytes[4..8].copy_from_slice(&(36 + size).to_le_bytes());
    bytes[40..44].copy_from_slice(&size.to_le_bytes());
    for i in 0..24_000 {
        let value = if i % 4000 == 0 { i16::MAX } else { 0 };
        bytes.extend(value.to_le_bytes());
        bytes.extend(value.to_le_bytes());
    }
    bytes
}

fn settings() -> Beats {
    Beats { min_bpm: 120, max_bpm: 120, ..Default::default() }
}

#[test]
fn beat_grid_needs_confidence_and_checks_corrections() {
    let options = BeatOptions::default();
    assert!(review(&wav(), settings(), &options, &|| false).err().unwrap().contains("confidence"));
    let bytes = clicks();
    assert!(review(&bytes, settings(), &options, &|| true).is_err());
    for (speed, count) in [(BeatSpeed::Half, 3), (BeatSpeed::Detected, 6), (BeatSpeed::Double, 12)] {
        let options = BeatOptions { speed, ..Default::default() };
        let (grid, _) = review(&bytes, settings(), &options, &|| false).unwrap();
        assert_eq!(grid.samples().len(), count);
    }
    for edit in [BeatEdit::Move(2, 0), BeatEdit::Insert(1, 0), BeatEdit::Remove(7), BeatEdit::Remove(0)] {
        let options = BeatOptions { edits: vec![edit], ..Default::default() };
        assert!(review(&bytes, settings(), &options, &|| false).is_err());
    }
}

#[test]
fn reviewed_grid_is_a_single_native_edit_and_refuses_collisions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clicks.wav");
    std::fs::write(&path, clicks()).unwrap();
    let mut s = fixture(Command::Beats(settings()));
    let scene = choose(&s, &path);
    std::fs::write(dir.path().join("beats.craftplugin"), scene.offer.tool.pack().unwrap()).unwrap();
    let library = Catalog::scan(dir.path(), || false).unwrap();
    let target = library.entries.first().unwrap().target(Host::EffectCraft).unwrap();
    assert!(target.refusal.is_none() && matches!(target.route, Route::Tool));
    let before = s.project.clone();
    let p = s.enable_scene(&scene).unwrap();
    let options = BeatOptions { phase_samples: 80, edits: vec![BeatEdit::Move(2, 4250), BeatEdit::Remove(3), BeatEdit::Insert(3, 8200)], ..Default::default() };
    let v = worker(|wake| s.preview_scene_with_beats(&p, options, wake)).unwrap();
    assert!(v.summary.contains("BPM") && v.summary.contains("confidence"));
    assert_eq!(v.frames().len(), 6);
    assert!(Arc::ptr_eq(&before, &s.project));
    let verified = verify(&s, &p, v).unwrap();
    s.apply_verified_cue(p, verified).unwrap();
    let expected = [80, 4250, 8200, 12080, 16080, 20080].map(|n| Tick::from_units(n, 8000));
    let times: Vec<_> = s.active_comp().unwrap().markers.iter().map(|m| m.time).collect();
    assert_eq!(times, expected);
    let applied = s.project.clone();
    assert!(preview(&s, &choose(&s, &path)).is_err());
    assert!(Arc::ptr_eq(&applied, &s.project));
    assert!(s.undo());
    assert_eq!(s.active_comp(), before.comp(scene.target.comp));
}

#[test]
fn refreshed_cancelled_and_changed_audio_cannot_apply() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clicks.wav");
    std::fs::write(&path, clicks()).unwrap();
    let mut s = fixture(Command::Beats(settings()));
    let before = s.project.clone();
    let scene = choose(&s, &path);
    let (p, v) = preview(&s, &scene).unwrap();
    let verified = verify(&s, &p, v).unwrap();
    let _fresh = worker(|wake| s.preview_scene_with_beats(&p, BeatOptions { speed: BeatSpeed::Double, ..Default::default() }, wake)).unwrap();
    assert!(s.apply_verified_cue(p, verified).is_err());
    let (p, v) = preview(&s, &scene).unwrap();
    let verified = verify(&s, &p, v).unwrap();
    p.cancel();
    assert!(s.apply_verified_cue(p, verified).is_err());
    let (p, v) = preview(&s, &scene).unwrap();
    std::fs::write(&path, wav()).unwrap();
    assert!(verify(&s, &p, v).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
}
