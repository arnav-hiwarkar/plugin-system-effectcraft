use super::super::{Command, Permission, Preview, Session};
use super::*;
use craft_plugin_review::tool::Tool;
use serde_json::json;
use std::sync::Arc;

fn fixture(w: Wipe) -> Session {
    let mut s = Session::default();
    s.execute("comp.new", json!({"name":"Pair","width":288,"height":162,"duration":3,"frameRate":30})).unwrap();
    for color in [[0, 0, 1], [1, 0, 0]] {
        s.execute("layer.newSolid", json!({"color":color})).unwrap();
    }
    let cid = s.active_comp_id().unwrap();
    let project = Arc::make_mut(&mut s.project);
    project.settings.bit_depth = effectcraft_project::BitDepth::Bpc32;
    let c = project.comp_mut(cid).unwrap();
    let rate = c.frame_rate;
    c.layers[0].start_time = rate.tick_of(2);
    c.layers[0].in_point = rate.tick_of(2);
    c.layers[0].out_point = rate.tick_of(15);
    c.layers[1].in_point = rate.tick_of(6);
    s.state.selected_layers = vec![c.layers[1].id, c.layers[0].id];
    let tool = Tool { schema: "craft.tool.1".into(), id: "studio.example.wipe".into(), title: "Wipe".into(), version: [1, 0, 0], command: Command::Wipe(w) };
    s.plugin_review_import(&tool.pack().unwrap()).unwrap();
    s
}

fn proposal(s: &Session) -> (Permission, Preview) {
    let scene = s.scene_offer().unwrap();
    let Command::Wipe(w) = scene.offer.tool.command else { panic!() };
    let p = s.enable_scene(&scene).unwrap();
    let ticket = p.grant.begin(&s.plugin_review, &scene.target).unwrap();
    let Staged { project, frames, images, summary } = stage(&scene.target, w, &|| ticket.is_cancelled()).unwrap();
    (p, Preview { filter_files: Default::default(), ticket, project, frames, images, summary, output: None })
}

#[test]
fn reopened_native_frames_match_sdk_preview_and_one_undo_restores_stack() {
    for (slant, reverse, softness) in [(0.375, true, 0.23), (-0.6, false, 0.4), (0., true, 0.000001)] {
        let mut s = fixture(Wipe { slant, reverse, softness });
        let before = s.project.clone();
        let cid = s.active_comp_id().unwrap();
        let (p, v) = proposal(&s);
        assert!(Arc::ptr_eq(&before, &s.project));
        assert_eq!(v.frames().len(), 9);
        let samples: Vec<_> = (0..9).map(|i| v.wipe_image(i).unwrap().1.to_vec()).collect();
        assert_ne!(samples[0], samples[8]);
        s.apply_scene(p, v).unwrap();
        let saved = Project::from_json(&s.project.to_json()).unwrap();
        let comp = saved.comp(cid).unwrap();
        assert_eq!(comp.layers[1], before.comp(cid).unwrap().layers[1]);
        let fx = comp.layers[0].effects().unwrap().sub(ID).unwrap();
        let keys = &fx.get("progress").unwrap().keys;
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].time, comp.frame_rate.tick_of(4));
        assert_eq!(keys[1].time, comp.frame_rate.tick_of(12));
        for (i, sample) in samples.iter().enumerate() {
            let img = effectcraft_render::render_frame(&saved, cid, comp.frame_rate.tick_of(6 + i as i64), 1.);
            assert_eq!(img.data.len() * 4, sample.len());
            for (pixel, expected) in img.data.iter().zip(sample.chunks_exact(4)) {
                for (&v, &byte) in pixel.iter().zip(expected) {
                    assert!((v * 255. - f32::from(byte)).abs() < 0.51);
                }
            }
        }
        assert!(s.undo());
        assert_eq!(before.comp(cid), s.active_comp());
    }
}

#[test]
fn stale_selection_cancel_and_interrupted_work_never_apply() {
    let w = Wipe { slant: 0.2, reverse: true, softness: 0.1 };
    let mut s = fixture(w);
    let before = s.project.clone();
    let target = s.scene_target().unwrap();
    let checks = std::cell::Cell::new(0);
    assert!(
        stage(&target, w, &|| {
            checks.set(checks.get() + 1);
            checks.get() > 10
        })
        .is_err()
    );
    assert!(checks.get() > 10);
    let (p, v) = proposal(&s);
    p.cancel();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s);
    s.state.selected_layers.pop();
    assert!(s.apply_scene(p, v).is_err());
    assert!(s.scene_offer().is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
}

#[test]
fn rejects_third_input_transparency_links_and_short_overlap() {
    let mut s = fixture(Wipe { slant: 0., reverse: false, softness: 1. });
    let cid = s.active_comp_id().unwrap();
    let before = s.project.clone();
    assert!(s.scene_offer().is_ok());
    for i in 0..5 {
        s.project = before.clone();
        let c = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap();
        let id = c.layers[0].id;
        match i {
            0 => {
                let extra = c.layers[1].clone();
                c.layers.push(extra);
            }
            1 => c.layers[0].props.prop_mut("transform/opacity").unwrap().value = Value::Scalar(90.),
            2 => c.layers[1].parent = Some(id),
            3 => c.layers[0].out_point = c.frame_rate.tick_of(8),
            _ => c.layers[1].switches.guide = true,
        }
        assert!(s.scene_offer().is_err());
    }
}

#[test]
fn library_tool_requires_consent_and_reimport_invalidates_preview() {
    use craft_plugin_review::library::{Catalog, Host, Route};
    assert!(effectcraft_effects::needs_consent(ID));
    assert!(effectcraft_effects::consent_only(ID).is_some());
    let mut s = fixture(Wipe { slant: 0., reverse: false, softness: 0.25 });
    let before = s.project.clone();
    let bytes = s.scene_offer().unwrap().offer.tool.pack().unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("wipe.craftplugin"), bytes).unwrap();
    let library = Catalog::scan(dir.path(), || false).unwrap();
    let entry = library.entries.first().unwrap();
    assert!(matches!(entry.target(Host::EffectCraft).unwrap().route, Route::Tool));
    assert!(!s.plugin_review_entry(entry).unwrap().enabled);
    let (permission, preview) = proposal(&s);
    assert!(!s.plugin_review_entry(entry).unwrap().enabled);
    assert!(s.apply_scene(permission, preview).is_err());
    assert!(Arc::ptr_eq(&before, &s.project));
}

use super::super::PreviewTask;
use effectcraft_project::{Footage, FootageKind, ItemId, Proxy};
use effectcraft_render::{
    FootageSource,
    reads::{FileStamp, ReadFile, ReadLog},
};

fn run<T: Send + 'static>(start: impl FnOnce(Box<dyn FnOnce() + Send>) -> Result<PreviewTask<T>, String>) -> Result<T, String> {
    static WORKER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = WORKER.lock().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let task = start(Box::new(move || {
        let _ = tx.send(());
    }))?;
    rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
    task.poll().unwrap()
}

// Both PNGs are generated here. Each varies spatially so replacing an input
// with a solid or swapping the source coordinates changes the preview.
fn stills() -> (Session, tempfile::TempDir, [std::path::PathBuf; 2]) {
    let mut s = fixture(Wipe { slant: 0.2, reverse: false, softness: 0.1 });
    let dir = tempfile::tempdir().unwrap();
    let paths = ["upper.png", "lower.png"].map(|name| dir.path().canonicalize().unwrap().join(name));
    let cid = s.active_comp_id().unwrap();
    let p = Arc::make_mut(&mut s.project);
    for (i, path) in paths.iter().enumerate() {
        image::RgbaImage::from_fn(288, 162, |x, y| image::Rgba([x as u8, y as u8, (i * 255) as u8, 255])).save(path).unwrap();
        let item = p.comp(cid).unwrap().layers[i].source.item().unwrap();
        p.item_mut(item).unwrap().kind = ItemKind::Footage(effectcraft_media::probe(path).unwrap());
        p.comp_mut(cid).unwrap().layers[i].source = LayerSource::Footage { item };
    }
    s.footage = Arc::new(effectcraft_media::MediaPool::new());
    (s, dir, paths)
}

fn approved(s: &Session) -> Permission {
    let p = s.enable_scene(&s.scene_offer().unwrap()).unwrap();
    assert_eq!(p.wipe_approvals(), Some([false, false]));
    run(|wake| s.approve_wipe_input(&p, 1, wake)).unwrap();
    assert_eq!(p.wipe_approvals(), Some([false, true]));
    assert!(run(|wake| s.preview_scene(&p, wake)).is_err());
    run(|wake| s.approve_wipe_input(&p, 0, wake)).unwrap();
    p
}

#[test]
fn two_pngs_require_separate_reads_and_verified_apply_matches_reopened_cpu_frames() {
    let (mut s, _dir, _paths) = stills();
    let before = s.project.clone();
    let cid = s.active_comp_id().unwrap();
    let p = approved(&s);
    let v = run(|wake| s.preview_scene(&p, wake)).unwrap();
    let images: Vec<_> = (0..9).map(|i| v.wipe_image(i).unwrap().1.to_vec()).collect();
    assert_ne!(images[0], images[8]);
    assert_ne!(&images[0][..4], &images[0][4..8]);
    let verified = run(|wake| s.verify_wipe(&p, v, wake)).unwrap();
    assert!(Arc::ptr_eq(&before, &s.project));
    s.apply_verified_wipe(p, verified).unwrap();
    let saved = Project::from_json(&s.project.to_json()).unwrap();
    let c = saved.comp(cid).unwrap();
    assert_eq!(c.layers[1], before.comp(cid).unwrap().layers[1]);
    let pool = effectcraft_media::MediaPool::new();
    let renderer = effectcraft_render::Renderer::new(&saved, &pool, Default::default());
    for (i, expected) in images.iter().enumerate() {
        let rendered = renderer.comp_frame_checked(cid, c.frame_rate.tick_of(6 + i as i64)).unwrap();
        for (px, bytes) in rendered.data.iter().zip(expected.chunks_exact(4)) {
            assert_eq!(px.map(|v| (v.clamp(0., 1.) * 255.).round() as u8), bytes);
        }
    }
    assert!(s.undo());
    assert_eq!(s.active_comp(), before.comp(cid));
}

#[test]
fn files_changed_before_preview_before_apply_or_after_verification_never_commit() {
    for stage in 0..4 {
        let (mut s, _dir, paths) = stills();
        let before = s.project.clone();
        let p = approved(&s);
        let change = || {
            let path = &paths[stage % 2];
            let mut bytes = std::fs::read(path).unwrap();
            bytes[0] ^= 1;
            std::fs::write(path, bytes).unwrap();
        };
        if stage == 0 {
            change();
            assert!(run(|wake| s.preview_scene(&p, wake)).is_err());
        } else {
            let v = run(|wake| s.preview_scene(&p, wake)).unwrap();
            match stage {
                1 => {
                    change();
                    assert!(run(|wake| s.verify_wipe(&p, v, wake)).is_err());
                }
                2 => {
                    let verified = run(|wake| s.verify_wipe(&p, v, wake)).unwrap();
                    change();
                    assert!(s.apply_verified_wipe(p, verified).is_err());
                }
                _ => assert!(s.apply_scene(p, v).is_err()),
            }
        }
        assert!(Arc::ptr_eq(&before, &s.project));
    }
}

#[test]
fn even_disabled_proxies_adjustments_and_transparent_inputs_are_refused() {
    let (mut s, _dir, paths) = stills();
    let cid = s.active_comp_id().unwrap();
    let before = s.project.clone();
    let p = Arc::make_mut(&mut s.project);
    let id = p.comp(cid).unwrap().layers[1].source.item().unwrap();
    p.item_mut(id).unwrap().proxy = Some(Box::new(Proxy { footage: Footage::default(), enabled: false }));
    assert!(s.scene_offer().is_err());
    s.project = before.clone();
    Arc::make_mut(&mut s.project).comp_mut(cid).unwrap().layers[0].switches.adjustment = true;
    assert!(s.scene_offer().is_err());
    s.project = before;
    image::RgbaImage::new(288, 162).save(&paths[0]).unwrap();
    let p = approved(&s);
    assert!(run(|wake| s.preview_scene(&p, wake)).is_err());
}

// Synthetic decoder with file receipts. Real still decoding is exercised above.
// Source times differ by two frames and must not be replaced by comp time.
struct Movies {
    paths: [String; 2],
    reads: std::sync::Mutex<Vec<(usize, i64)>>,
    transparent: Option<i64>,
}

impl FootageSource for Movies {
    fn recording(&self, log: &ReadLog, f: &mut dyn FnMut()) {
        f();
        let i = self.reads.lock().unwrap().last().unwrap().0;
        let path = &self.paths[i];
        log.note(ReadFile::new(path.as_str(), FileStamp::native(path).unwrap()));
    }
    fn frame(&self, _: ItemId, file: &Footage, time: Tick) -> Option<Arc<effectcraft_raster::Image>> {
        let i = self.paths.iter().position(|p| *p == file.path).unwrap();
        let n = file.frame_rate.frame_at(time);
        self.reads.lock().unwrap().push((i, n));
        let mut image = effectcraft_raster::Image::new(288, 162);
        image.data.fill([n as f32 / 32., i as f32, 0., 1.]);
        if i == 0 && Some(n) == self.transparent {
            image.set(0, 0, [0.; 4]);
        }
        Some(Arc::new(image))
    }
}

#[test]
fn movie_times_follow_each_trim_and_unsampled_transparency_stops_the_wipe() {
    for transparent in [None, Some(5)] {
        let (mut s, _dir, paths) = stills();
        let cid = s.active_comp_id().unwrap();
        let p = Arc::make_mut(&mut s.project);
        let rate = p.comp(cid).unwrap().frame_rate;
        p.comp_mut(cid).unwrap().layers[0].out_point = rate.tick_of(23);
        let paths = paths.map(|path| path.with_extension("mov").to_str().unwrap().to_owned());
        for (i, path) in paths.iter().enumerate() {
            std::fs::write(path, [i as u8]).unwrap();
            let id = p.comp(cid).unwrap().layers[i].source.item().unwrap();
            let ItemKind::Footage(file) = &mut p.item_mut(id).unwrap().kind else { panic!() };
            file.kind = FootageKind::Video;
            file.path = path.clone();
            file.frame_rate = rate;
            file.duration = rate.tick_of(90);
        }
        let reader = Arc::new(Movies { paths, reads: Default::default(), transparent });
        s.footage = reader.clone();
        let p = approved(&s);
        assert!(reader.reads.lock().unwrap().is_empty());
        let preview = run(|wake| s.preview_scene(&p, wake));
        if transparent.is_some() {
            assert!(preview.is_err());
            continue;
        }
        let v = preview.unwrap();
        let expected: Vec<_> = (6..=22).flat_map(|n| [(0, n - 2), (1, n)]).collect();
        assert_eq!(*reader.reads.lock().unwrap(), expected);
        assert_eq!(v.wipe_image(0).unwrap().1[0], 32);
        assert_eq!(v.wipe_image(8).unwrap().1[0], 175);
        p.cancel();
        assert!(run(|wake| s.verify_wipe(&p, v, wake)).is_err());
    }
}

#[test]
fn interrupted_file_scan_discards_the_private_project() {
    let (s, _dir, _paths) = stills();
    let before = s.project.clone();
    let permission = approved(&s);
    let Command::Wipe(w) = permission.scene.offer.tool.command else { panic!() };
    let checks = std::cell::Cell::new(0);
    let reader = effectcraft_render::CancellableFootage { inner: s.footage.as_ref(), cancel: Arc::new(false.into()) };
    let result = stage_files(&permission.scene.target, w, permission.wipe_files.as_ref().unwrap(), &reader, &|| {
        checks.set(checks.get() + 1);
        checks.get() > 30
    });
    assert!(result.is_err());
    assert!(checks.get() > 30);
    assert!(Arc::ptr_eq(&before, &s.project));
}

#[test]
fn either_embedded_input_disqualifies_the_wipe() {
    for index in 0..2 {
        let (mut s, _dir, _) = stills();
        assert!(s.scene_offer().is_ok());
        let cid = s.active_comp_id().unwrap();
        let project = Arc::make_mut(&mut s.project);
        let item = project.comp(cid).unwrap().layers[index].source.item().unwrap();
        let rate = project.comp(cid).unwrap().frame_rate;
        let ItemKind::Footage(file) = &mut project.item_mut(item).unwrap().kind else { panic!() };
        file.frame_rate = rate;
        let first = if index == 0 { 4 } else { 6 };
        let bake = effectcraft_project::FlowBake::new(item, [288, 162], rate, first, vec![0; 288 * 162 * 4]).unwrap();
        project.comp_mut(cid).unwrap().layers[index].flow = Some(Arc::new(bake));
        assert!(s.scene_offer().is_err());
    }
}
