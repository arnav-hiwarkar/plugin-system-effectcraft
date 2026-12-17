use super::*;
use crate::tests::track::{H, W, setup};
use craft_plugin_review::tool::Tool;
use effectcraft_project::{LayerId, Project};
use effectcraft_raster::Image;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const REGION: Region = Region { origin: [19, 27], size: [96, 80], count: 3 };
const CENTERS: pin::Centers = [[20, 20], [70, 20], [70, 60], [20, 60]];

fn package(stabilize: bool) -> Vec<u8> {
    Tool {
        schema: "craft.tool.1".into(),
        id: "studio.example.track".into(),
        title: "Track".into(),
        version: [1, 0, 0],
        command: Command::Track { radius: 6, stabilize },
    }
    .pack()
    .unwrap()
}

struct Counted(Arc<dyn FootageSource>, Arc<AtomicUsize>);

impl FootageSource for Counted {
    fn frame(&self, item: ItemId, footage: &effectcraft_project::Footage, time: Tick) -> Option<Arc<Image>> {
        self.1.fetch_add(1, Ordering::Relaxed);
        self.0.frame(item, footage, time)
    }
}

fn fixture(stabilize: bool, jump: bool) -> (Session, Arc<AtomicUsize>) {
    let reads = Arc::new(AtomicUsize::default());
    let (mut s, source, _) = setup(move |i| {
        let mut image = Image::new(W, H);
        let shift = if jump && i > 0 { 14 } else { 2 * i };
        for [x, y] in CENTERS {
            for j in 0..11 {
                for k in 0..11 {
                    let v = ((k * 73 + j * 31 + k * j * 17) % 181) as f32 / 255.;
                    image.set(REGION.origin[0] + x as u32 + shift + k - 5, REGION.origin[1] + y as u32 + j - 5, [v, v, v, 1.]);
                }
            }
        }
        image
    });
    s.footage = Arc::new(Counted(s.footage.clone(), reads.clone()));
    if !stabilize {
        let id = s.execute("layer.newSolid", json!({"width":W,"height":H})).unwrap()["layer"].as_u64().unwrap();
        s.state.selected_layers = vec![source, LayerId(id)];
    }
    s.plugin_review_import(&package(stabilize)).unwrap();
    (s, reads)
}

fn begin(s: &Session) -> Run {
    let r = s.enable_tracking(s.tracking_offer().unwrap(), REGION).unwrap();
    let r = r.step(s.footage.as_ref(), None, || false).unwrap();
    assert!(r.needs_anchor().is_some());
    r.step(s.footage.as_ref(), Some(CENTERS), || false).unwrap()
}

#[test]
fn closing_interrupts_tracking_before_another_read() {
    let (mut s, reads) = fixture(false, false);
    let run = begin(&s);
    let count = reads.load(Ordering::Relaxed);
    s.execute("file.closeProject", json!({})).unwrap();
    assert!(run.ticket.is_cancelled());
    assert!(run.step(s.footage.as_ref(), None, || false).is_err());
    assert_eq!(reads.load(Ordering::Relaxed), count);
}

fn complete(s: &Session) -> Run {
    let mut r = begin(s);
    while r.following() {
        r = r.step(s.footage.as_ref(), None, || false).unwrap();
    }
    assert!(r.needs_anchor().is_none());
    r
}

#[test]
fn four_native_tracks_survive_reopen_and_undo_together() {
    let (mut s, reads) = fixture(false, false);
    let before = s.project.clone();
    let cid = s.active_comp_id().unwrap();
    let source = s.state.selected_layers[0];
    let dest = s.state.selected_layers[1];
    let mut run = complete(&s);
    let initial = run.output(0).unwrap();
    assert_eq!(initial[0], [39.5, 47.5]);
    assert!(run.output(2).unwrap()[0][0] > initial[0][0] + 3.);
    let middle = run.output(1).unwrap();
    run.correct(0, 0, Some([0.; 2])).unwrap();
    run.correct(2, 0, Some([4., 0.])).unwrap();
    let adjusted = run.output(1).unwrap();
    assert!(adjusted[0][0] > middle[0][0] + 1.);
    assert!(run.correction(1, 0).is_none());
    let sampled = run.evaluated_offset(1, 0).unwrap();
    run.correct(1, 0, Some(sampled)).unwrap();
    assert_eq!(run.output(1).unwrap(), adjusted);
    assert_eq!(run.output(0).unwrap(), initial);
    assert_eq!(run.output(1).unwrap(), adjusted);
    assert!(Arc::ptr_eq(&s.project, &before));
    s.apply_tracking(run).unwrap();
    assert_eq!(reads.load(Ordering::Relaxed), REGION.count);
    assert_eq!(before.comp(cid).unwrap().layer(source), s.active_comp().unwrap().layer(source));
    let reopened = Project::from_json(&s.project.to_file_json().unwrap()).unwrap();
    let fx = reopened.comp(cid).unwrap().layer(dest).unwrap().effects().unwrap().groups().next().unwrap();
    assert_eq!(fx.match_id, "ec.distort.cornerpin");
    for (name, expected) in ["ul", "ur", "lr", "ll"].into_iter().zip(adjusted) {
        let keys = &fx.get(name).unwrap().keys;
        assert_eq!(keys.len(), REGION.count);
        let Value::Vec2(point) = keys[1].value else { panic!() };
        assert!((point[0] - expected[0]).abs() < 1e-6 && (point[1] - expected[1]).abs() < 1e-6);
    }
    assert!(s.undo());
    assert_eq!(s.active_comp(), before.comp(cid));
}

#[test]
fn stabilization_projects_full_frame_in_reverse() {
    let (mut s, _) = fixture(true, false);
    let run = complete(&s);
    let first = run.output(0).unwrap();
    let last = run.output(2).unwrap();
    let (size, preview) = run.stabilized_crop(2).unwrap();
    assert_eq!(size, REGION.size.map(|d| d as usize));
    assert!(preview.chunks_exact(4).any(|p| p[3] == 0));
    assert!(preview.chunks_exact(4).any(|p| p[3] > 0 && p[0] > 0));
    assert!(first[2][0] > f64::from(W) - 0.01 && first[2][1] > f64::from(H) - 0.01);
    for (a, b) in first.into_iter().zip(last) {
        assert!(b[0] < a[0] - 3.);
    }
    s.apply_tracking(run).unwrap();
    assert!(s.undo());
}

#[test]
fn folded_correction_blocks_the_whole_bake_until_removed() {
    let (s, reads) = fixture(false, false);
    let mut run = complete(&s);
    let original = run.pins().unwrap();
    run.correct(1, 0, Some([70., 0.])).unwrap();
    assert!(run.pins().is_err());
    run.correct(1, 0, None).unwrap();
    assert_eq!(run.pins().unwrap(), original);
    assert_eq!(reads.load(Ordering::Relaxed), REGION.count);
}

#[test]
fn loss_pauses_before_the_next_read_and_reuses_cached_anchor() {
    let (s, reads) = fixture(false, true);
    let run = begin(&s).step(s.footage.as_ref(), None, || false).unwrap();
    assert!(run.needs_anchor().is_some());
    assert!(run.pins().is_err());
    assert_eq!(reads.load(Ordering::Relaxed), 2);
    let run = run.step(s.footage.as_ref(), Some(CENTERS.map(|[x, y]| [x + 14, y])), || false).unwrap();
    assert!(run.following());
    let run = run.step(s.footage.as_ref(), None, || false).unwrap();
    assert!(run.output(2).unwrap()[1][0] > run.output(0).unwrap()[1][0] + 13.);
    assert_eq!(reads.load(Ordering::Relaxed), REGION.count);
}

#[test]
fn invalid_scope_cancel_and_stale_selection_stop_before_decoding() {
    let (mut s, reads) = fixture(false, false);
    let offer = s.tracking_offer().unwrap();
    assert!(s.enable_tracking(offer.clone(), Region { origin: [u32::MAX, 0], ..REGION }).is_err());
    let run = s.enable_tracking(offer.clone(), REGION).unwrap();
    assert!(run.step(s.footage.as_ref(), None, || true).is_err());
    let run = s.enable_tracking(offer, REGION).unwrap();
    s.state.selected_layers.reverse();
    assert!(s.tracking_step(run, None, || {}).is_err());
    assert_eq!(reads.load(Ordering::Relaxed), 0);
}

#[test]
fn identical_import_and_footage_reload_invalidate_review() {
    for reload in [false, true] {
        let (mut s, _) = fixture(true, false);
        let run = complete(&s);
        let before = s.project.clone();
        if reload {
            s.footage_reloads.fetch_add(1, Ordering::Release);
        } else {
            s.plugin_review_import(&package(true)).unwrap();
        }
        assert!(s.apply_tracking(run).is_err());
        assert!(Arc::ptr_eq(&before, &s.project));
    }
}

#[test]
fn corrected_track_file_bakes_preview_without_decoding_and_reopens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("track.json");
    let (source, _) = fixture(false, false);
    let mut run = complete(&source);
    run.correct(0, 0, Some([0.; 2])).unwrap();
    run.correct(2, 0, Some([4., 0.])).unwrap();
    let export = source.review_track_export(&run, &path).unwrap();
    assert!(!path.exists());
    let digest = export.digest().to_owned();
    assert_eq!(source.save_track_file(&run, export).unwrap(), digest);
    source.check_tracking_run(&run).unwrap();

    let (mut shifted, reads) = fixture(false, false);
    let rate = shifted.active_comp().unwrap().frame_rate;
    shifted.set_time(rate.tick_of(1));
    assert!(shifted.preview_track_file(shifted.tracking_offer().unwrap(), &path).is_err());
    assert_eq!(reads.load(Ordering::Relaxed), 0);

    for stabilize in [false, true] {
        let (mut s, reads) = fixture(stabilize, false);
        let before = s.project.clone();
        let cid = s.active_comp_id().unwrap();
        let dest = *s.state.selected_layers.last().unwrap();
        let preview = s.preview_track_file(s.tracking_offer().unwrap(), &path).unwrap();
        assert_eq!(preview.digest(), digest);
        assert_eq!(preview.track().keys().len(), 2);
        let expected = preview.pins().to_vec();
        if !stabilize {
            assert_eq!(expected, run.pins().unwrap());
        } else {
            assert!(expected[2][1][0] < expected[0][1][0]);
        }
        assert!(Arc::ptr_eq(&before, &s.project));
        s.apply_track_file(preview).unwrap();
        assert_eq!(reads.load(Ordering::Relaxed), 0);
        let reopened = Project::from_json(&s.project.to_file_json().unwrap()).unwrap();
        let fx = reopened.comp(cid).unwrap().layer(dest).unwrap().effects().unwrap().groups().next().unwrap();
        for (i, name) in ["ul", "ur", "lr", "ll"].into_iter().enumerate() {
            let keys = &fx.get(name).unwrap().keys;
            assert_eq!(keys.len(), expected.len());
            for (key, quad) in keys.iter().zip(&expected) {
                let Value::Vec2(point) = key.value else { panic!() };
                assert!((point[0] - quad[i][0]).abs() < 1e-6 && (point[1] - quad[i][1]).abs() < 1e-6);
            }
        }
        assert!(s.undo());
        assert_eq!(s.active_comp(), before.comp(cid));
    }
}

#[test]
fn export_requires_current_corrections_and_never_replaces_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("track.json");
    let (s, _) = fixture(false, false);
    let before = s.project.clone();
    let mut run = complete(&s);
    drop(s.review_track_export(&run, &path).unwrap());
    assert!(!path.exists());
    let stale = s.review_track_export(&run, &path).unwrap();
    run.correct(1, 0, Some([1., 0.])).unwrap();
    assert!(s.save_track_file(&run, stale).is_err());
    assert!(!path.exists());
    let current = s.review_track_export(&run, &path).unwrap();
    std::fs::write(&path, b"keep").unwrap();
    assert!(s.save_track_file(&run, current).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"keep");
    let other = dir.path().join("cancelled.json");
    let cancelled = s.review_track_export(&run, &other).unwrap();
    run.grant.cancel();
    assert!(s.save_track_file(&run, cancelled).is_err());
    assert!(!other.exists());
    assert!(Arc::ptr_eq(&s.project, &before));
}

#[test]
fn changed_bytes_selection_and_reimport_refuse_the_preview() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("track.json");
    let (mut s, reads) = fixture(false, false);
    let before = s.project.clone();
    let run = complete(&s);
    let export = s.review_track_export(&run, &path).unwrap();
    s.save_track_file(&run, export).unwrap();
    let preview = |s: &Session| s.preview_track_file(s.tracking_offer().unwrap(), &path).unwrap();
    drop(preview(&s));
    let changed = preview(&s);
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.push(b' ');
    std::fs::write(&path, bytes).unwrap();
    assert!(s.apply_track_file(changed).is_err());
    let stale = preview(&s);
    s.plugin_review_import(&package(false)).unwrap();
    assert!(s.apply_track_file(stale).is_err());
    let moved = preview(&s);
    s.state.selected_layers.reverse();
    assert!(s.apply_track_file(moved).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
    assert_eq!(reads.load(Ordering::Relaxed), REGION.count);
}
