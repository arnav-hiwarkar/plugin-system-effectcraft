mod beats;
use super::super::{Permission, Preview};
use super::*;
use craft_plugin_review::{field::cues::OnsetControls, tool::Tool};
use std::sync::Arc;

const SRT: &str = "1\n00:00:00,100 --> 00:00:00,500\nSea\nwind\n\n2\n00:00:00,500 --> 00:00:01,000\nHarbor\n";

fn fixture(command: Command) -> Session {
    let mut s = Session::default();
    s.execute("comp.new", serde_json::json!({"name":"Cues","width":640,"height":360,"duration":3,"frameRate":30})).unwrap();
    let tool = Tool { schema: "craft.tool.1".into(), id: "studio.example.cues".into(), title: "Cues".into(), version: [1, 0, 0], command };
    s.plugin_review_import(&tool.pack().unwrap()).unwrap();
    s
}

fn worker<T: Send + 'static>(start: impl FnOnce(Box<dyn FnOnce() + Send>) -> Result<PreviewTask<T>, String>) -> Result<T, String> {
    // Cue tests share the SDK's bounded preview slots with other editor tests.
    static CUE_WORKER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = CUE_WORKER.lock().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let task = start(Box::new(move || {
        let _ = tx.send(());
    }))?;
    rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
    task.poll().unwrap()
}

fn verify(s: &Session, p: &Permission, v: Preview) -> Result<VerifiedCue, String> {
    worker(|wake| s.verify_scene_cue(p, v, wake))
}

fn choose(s: &Session, path: &Path) -> Scene {
    let scene = s.scene_offer().unwrap();
    assert!(s.enable_scene(&scene).is_err());
    worker(|wake| s.choose_scene_cue(scene, path.to_owned(), wake)).unwrap()
}

fn preview(s: &Session, scene: &Scene) -> Result<(Permission, Preview), String> {
    let p = s.enable_scene(scene)?;
    let ticket = p.grant.begin(&s.plugin_review, &scene.target)?;
    let (project, frames, summary) = stage(scene, scene.cue.as_ref().unwrap(), &BeatOptions::default(), &|| ticket.is_cancelled())?;
    Ok((p, Preview { filter_files: Default::default(), ticket, project, frames, summary, images: vec![], output: None }))
}

#[test]
fn captions_preserve_lines_offsets_and_exclusive_end_in_one_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.srt");
    std::fs::write(&path, SRT).unwrap();
    let mut s = fixture(Command::Captions { max_lines: 2, offset_ms: -100 });
    let before = s.project.clone();
    let scene = choose(&s, &path);
    let (p, v) = preview(&s, &scene).unwrap();
    assert_eq!(v.frames().len(), 2);
    assert!(Arc::ptr_eq(&before, &s.project));
    let verified = verify(&s, &p, v).unwrap();
    s.apply_verified_cue(p, verified).unwrap();
    let comp = s.active_comp().unwrap();
    assert_eq!(comp.layers.len(), 2);
    let mut layers = comp.layers.iter();
    let first = layers.next().unwrap();
    assert_eq!(first.in_point, Tick::ZERO);
    assert_eq!(first.out_point, Tick::from_units(400, 1000));
    assert_eq!(first.out_point, layers.next().unwrap().in_point);
    assert!(matches!(&first.props.prop("text/sourceText").unwrap().value,Value::Text(doc) if doc.text=="Sea\nwind"));
    drop(layers);
    assert!(s.undo());
    assert_eq!(s.active_comp(), before.comp(scene.target.comp));
}

#[test]
fn stale_bytes_selection_cancel_and_superseded_ticket_cannot_commit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.srt");
    std::fs::write(&path, SRT).unwrap();
    let mut s = fixture(Command::Captions { max_lines: 2, offset_ms: 0 });
    let before = s.project.clone();
    let scene = choose(&s, &path);
    let (p, v) = preview(&s, &scene).unwrap();
    let verified = verify(&s, &p, v).unwrap();
    p.cancel();
    assert!(s.apply_verified_cue(p, verified).is_err());
    let (p, v) = preview(&s, &scene).unwrap();
    let verified = verify(&s, &p, v).unwrap();
    let _new = p.grant.begin(&s.plugin_review, &scene.target).unwrap();
    assert!(s.apply_verified_cue(p, verified).is_err());
    let (p, v) = preview(&s, &scene).unwrap();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = preview(&s, &scene).unwrap();
    std::fs::write(&path, SRT.replace("Sea", "Bay")).unwrap();
    assert!(verify(&s, &p, v).is_err());
    assert!(preview(&s, &scene).is_err());
    let (p, v) = preview(&s, &choose(&s, &path)).unwrap();
    let verified = verify(&s, &p, v).unwrap();
    s.state.selected_layers.push(effectcraft_project::LayerId(999));
    assert!(s.apply_verified_cue(p, verified).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
}

#[test]
fn no_partial_captions_for_overflow_or_bad_time() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.srt");
    std::fs::write(&path, SRT).unwrap();
    for (max_lines, offset_ms) in [(1, 0), (2, -101), (2, 2100)] {
        let s = fixture(Command::Captions { max_lines, offset_ms });
        assert!(preview(&s, &choose(&s, &path)).is_err());
        assert!(s.active_comp().unwrap().layers.is_empty());
    }
}

fn wav() -> Vec<u8> {
    let mut bytes = b"RIFF".to_vec();
    let size = 4801u32 * 4;
    bytes.extend((size + 36).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    bytes.extend(8000u32.to_le_bytes());
    bytes.extend(32000u32.to_le_bytes());
    bytes.extend_from_slice(b"\x04\0\x10\0data");
    bytes.extend(size.to_le_bytes());
    for i in 0..4801 {
        let value: i16 = if matches!(i, 0 | 1600 | 4800) { 20000 } else { 0 };
        bytes.extend(value.to_le_bytes());
        bytes.extend(if i == 3200 { i16::MAX } else { value }.to_le_bytes());
    }
    bytes
}

#[test]
fn stereo_average_block_boundary_collision_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.wav");
    let bytes = wav();
    std::fs::write(&path, &bytes).unwrap();
    let controls = OnsetControls { threshold: 0.5, spacing_ms: 200 };
    assert!(wave::detect(&bytes[..bytes.len() - 1], controls, &|| false).is_err());
    assert!(wave::detect(&bytes, controls, &|| true).is_err());
    let mut s = fixture(Command::Markers(controls));
    let scene = choose(&s, &path);
    let (p, v) = preview(&s, &scene).unwrap();
    assert_eq!(v.frames().len(), 3);
    let verified = verify(&s, &p, v).unwrap();
    s.apply_verified_cue(p, verified).unwrap();
    let times: Vec<_> = s.active_comp().unwrap().markers.iter().map(|m| m.time).collect();
    assert_eq!(times, [Tick::ZERO, Tick::from_units(1600, 8000), Tick::from_units(4800, 8000)]);
    assert!(preview(&s, &choose(&s, &path)).is_err());
    assert!(s.undo());
    assert!(s.active_comp().unwrap().markers.is_empty());
}

#[test]
fn cancellation_interrupts_a_multiblock_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.wav");
    std::fs::write(&path, wav()).unwrap();
    let probes = std::cell::Cell::new(0);
    let result = CueKind::Audio.read(&path, &|| {
        probes.set(probes.get() + 1);
        probes.get() >= 3
    });
    assert!(result.is_err());
}
