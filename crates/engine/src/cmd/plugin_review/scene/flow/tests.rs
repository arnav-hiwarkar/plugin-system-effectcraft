use super::super::{Command, Permission, Preview, Project, Session};
use super::*;
use crate::tests::track::{H, W, frame_time, setup};
use craft_plugin_review::{
    library::{Catalog, Host, Route},
    tool::Tool,
};
use effectcraft_project::{BitDepth, Marker};
use effectcraft_raster::Image;

struct Recorded {
    inner: Arc<dyn FootageSource>,
    path: String,
    reads: Arc<std::sync::atomic::AtomicUsize>,
    stale: Option<usize>,
}

impl FootageSource for Recorded {
    fn private_movie_reader(&self) -> Option<Arc<dyn FootageSource>> {
        Some(Arc::new(Self { inner: self.inner.clone(), path: self.path.clone(), reads: self.reads.clone(), stale: self.stale }))
    }

    fn forget(&self, _: &str) {
        panic!("review must not evict playback");
    }

    fn frame(&self, item: ItemId, file: &Footage, time: Tick) -> Option<Arc<Image>> {
        self.inner.frame(item, file, time)
    }

    fn recording(&self, log: &ReadLog, f: &mut dyn FnMut()) {
        let n = self.reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        f();
        let current = FileStamp::native(&self.path).unwrap();
        let stamp = if self.stale == Some(n) { FileStamp::Native { len: 123, modified: Some(1) } } else { current };
        log.note(effectcraft_render::reads::ReadFile::new(self.path.as_str(), stamp));
    }
}

fn fixture(settings: Flow, make: impl Fn(u32) -> Image + Send + Sync + 'static) -> (Session, tempfile::TempDir) {
    let (mut s, clip, _) = setup(make);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.mov");
    // The native reader is the in-memory synthetic clip. Only file identity
    // comes from the temporary file.
    std::fs::write(&path, b"fixture").unwrap();
    let cid = s.active_comp_id().unwrap();
    let p = Arc::make_mut(&mut s.project);
    p.settings.bit_depth = BitDepth::Bpc32;
    let c = p.comp_mut(cid).unwrap();
    c.layers.retain(|l| l.id == clip);
    c.work_area = (Tick::ZERO, frame_time(3));
    let item = c.layers[0].source.item().unwrap();
    let ItemKind::Footage(f) = &mut p.item_mut(item).unwrap().kind else { panic!() };
    f.path = path.to_str().unwrap().into();
    s.footage = Arc::new(Recorded { inner: s.footage.clone(), path: f.path.clone(), reads: Default::default(), stale: None });
    let tool =
        Tool { schema: "craft.tool.1".into(), id: "studio.example.flow".into(), title: "Motion".into(), version: [1, 0, 0], command: Command::Flow(settings) };
    s.plugin_review_import(&tool.pack().unwrap()).unwrap();
    (s, dir)
}

fn request(inner: &dyn FootageSource) -> effectcraft_render::CancellableFootage<'_> {
    effectcraft_render::CancellableFootage { inner, cancel: Default::default() }
}

fn proposal(s: &Session) -> Result<(Permission, Preview), String> {
    let scene = s.scene_offer()?;
    let Command::Flow(settings) = scene.offer.tool.command else { panic!() };
    let p = s.enable_scene(&scene)?;
    let ticket = p.grant.begin(&s.plugin_review, &scene.target)?;
    let wipe::Staged { project, frames, images, summary } =
        stage(&scene.target, settings, p.movie.unwrap(), &request(s.footage.as_ref()), &|| ticket.is_cancelled())?;
    Ok((p, Preview { filter_files: Default::default(), ticket, project, frames, images, summary, output: None }))
}

fn sample(n: u32) -> Image {
    assert!(n < 3, "read beyond approved handle");
    let mut img = Image::new(W, H);
    img.data.fill([0.15 + n as f32 * 0.02, 0.1, 0.05, 0.5]);
    img
}

#[test]
fn library_preview_matches_reopened_movie_with_alpha_and_one_undo() {
    let (mut s, dir) = fixture(Flow { time: 1., ..Default::default() }, sample);
    let scene = s.scene_offer().unwrap();
    std::fs::write(dir.path().join("flow.craftplugin"), scene.offer.tool.pack().unwrap()).unwrap();
    let library = Catalog::scan(dir.path(), || false).unwrap();
    let entry = library.entries.first().unwrap();
    let target = entry.target(Host::EffectCraft).unwrap();
    assert!(target.refusal.is_none() && matches!(target.route, Route::Tool));
    s.plugin_review_entry(entry).unwrap();
    let before = s.project.clone();
    let cid = s.active_comp_id().unwrap();
    let (p, v) = proposal(&s).unwrap();
    assert!(Arc::ptr_eq(&before, &s.project));
    assert_eq!(v.frames().len(), 2);
    let previews: Vec<_> = (0..2).map(|i| v.wipe_image(i).unwrap().1[..4].to_vec()).collect();
    s.apply_scene(p, v).unwrap();
    let saved = Project::from_json(&s.project.to_json()).unwrap();
    let renderer = effectcraft_render::Renderer::new(&saved, s.footage.as_ref(), Default::default());
    for i in 0..3 {
        let image = renderer.comp_frame(cid, frame_time(i));
        let expected = sample((i + 1).min(2)).to_rgba8();
        assert_eq!(&image.to_rgba8()[..4], &expected[..4]);
        if i < 2 {
            assert_eq!(&previews[i as usize][..], &expected[..4]);
        }
    }
    assert!(s.undo());
    assert_eq!(s.active_comp(), before.comp(cid));
}

#[test]
fn moving_texture_blurs_and_cancel_or_changed_movie_prevents_publication() {
    let (mut s, dir) = fixture(Flow { time: 0., shutter: 1., ..Default::default() }, |n| {
        let mut img = Image::new(W, H);
        for y in 0..H {
            for x in 0..W {
                let u = x + 4 - 2 * n;
                let v = ((u * 73 + y * 31 + y * u * 17) % 181) as f32 / 255.;
                img.set(x, y, [v, v, v, 1.]);
            }
        }
        img
    });
    let before = s.project.clone();
    let (p, v) = proposal(&s).unwrap();
    let source = shot(&p.scene.target, Flow::default()).unwrap();
    let original = s.footage.frame(source.item, source.movie, Tick::ZERO).unwrap().to_rgba8();
    let baked = v.project.comp(p.scene.target.comp).unwrap().layers[0].flow.as_ref().unwrap();
    assert_ne!(baked.frame(source.item, source.movie, Tick::ZERO).unwrap(), original.as_slice());
    p.cancel();
    assert!(s.apply_scene(p, v).is_err());
    let (p, v) = proposal(&s).unwrap();
    std::fs::write(dir.path().join("shot.mov"), b"replacement").unwrap();
    assert!(s.apply_scene(p, v).is_err());
    assert!(Arc::ptr_eq(&s.project, &before));
}

#[test]
fn cuts_and_out_of_range_handles_refuse_the_whole_edit() {
    let (mut s, _dir) = fixture(Flow::default(), |n| {
        let mut image = Image::new(W, H);
        image.data.fill(if n == 0 { [0., 0., 0., 1.] } else { [1.; 4] });
        image
    });
    assert!(proposal(&s).err().unwrap().contains("cut"));
    let cid = s.active_comp_id().unwrap();
    let c = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap();
    c.markers.push(Marker { time: frame_time(1), ..Default::default() });
    assert!(s.scene_offer().is_err());
    let c = Arc::make_mut(&mut s.project).comp_mut(cid).unwrap();
    c.markers.clear();
    c.layers[0].out_point = frame_time(2);
    assert!(s.scene_offer().is_err());
}

#[test]
fn interrupted_preview_and_stale_selection_leave_no_bake() {
    let (mut s, _dir) = fixture(Flow::default(), sample);
    let before = s.project.clone();
    let scene = s.scene_offer().unwrap();
    let p = s.enable_scene(&scene).unwrap();
    let polls = std::cell::Cell::new(0);
    let stopped = || {
        polls.set(polls.get() + 1);
        polls.get() > 5
    };
    assert!(stage(&scene.target, Flow::default(), p.movie.unwrap(), &request(s.footage.as_ref()), &stopped).is_err());
    let (p, v) = proposal(&s).unwrap();
    s.state.selected_layers.clear();
    assert!(s.apply_scene(p, v).is_err());
    assert!(Arc::ptr_eq(&s.project, &before));
}

#[test]
fn unavailable_private_decoder_never_falls_back_to_playback() {
    struct Playback;
    impl FootageSource for Playback {
        fn frame(&self, _: ItemId, _: &Footage, _: Tick) -> Option<Arc<Image>> {
            panic!("unexpected playback read")
        }
        fn forget(&self, _: &str) {
            panic!("unexpected playback eviction")
        }
    }
    let (s, _dir) = fixture(Flow::default(), sample);
    let scene = s.scene_offer().unwrap();
    let p = s.enable_scene(&scene).unwrap();
    let error = stage(&scene.target, Flow::default(), p.movie.unwrap(), &request(&Playback), &|| false).err().unwrap();
    assert!(error.contains("Private movie decoding"));
}

#[test]
fn private_reader_observes_the_decoder_cancel_flag() {
    let (s, _dir) = fixture(Flow::default(), |_| panic!("cancelled decode started"));
    let scene = s.scene_offer().unwrap();
    let p = s.enable_scene(&scene).unwrap();
    let reader = request(s.footage.as_ref());
    reader.cancel.store(true, std::sync::atomic::Ordering::Release);
    // Keep the outer poll false to exercise the decoder's own stop flag.
    assert!(stage(&scene.target, Flow::default(), p.movie.unwrap(), &reader, &|| false).is_err());
}

#[test]
fn private_reader_checks_even_the_final_handle() {
    let (s, _dir) = fixture(Flow::default(), sample);
    let scene = s.scene_offer().unwrap();
    let p = s.enable_scene(&scene).unwrap();
    let path = shot(&scene.target, Flow::default()).unwrap().movie.path.clone();
    let reader = Recorded { inner: s.footage.clone(), path, reads: Default::default(), stale: Some(2) };
    let error = stage(&scene.target, Flow::default(), p.movie.unwrap(), &request(&reader), &|| false).err().unwrap();
    assert!(error.contains("Movie changed"));
    assert_eq!(reader.reads.load(std::sync::atomic::Ordering::Relaxed), 3);
}
