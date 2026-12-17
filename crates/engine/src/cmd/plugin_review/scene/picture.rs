//! One desktop still. Only a reviewed, single-use preview can reach the writer.
use super::{Command, LayerTarget, PreviewTask, Scene, Session, Ticket, ToolGrant};
pub use craft_plugin_review::picture::Receipt;
use craft_plugin_review::picture::{Frame, Picture, Preview, Profile};
use effectcraft_color::{ColorSpace, srgb_to_linear};
use effectcraft_raster::Image;
use effectcraft_render::{Backend, CancellableFootage, RenderOpts, Renderer};
use effectcraft_time::Tick;
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

pub(super) fn describe(t: &LayerTarget, settings: Picture) -> Result<String, String> {
    settings.validate()?;
    let c = t.project.comp(t.comp).ok_or("Missing composition.")?;
    if t.time < Tick::ZERO || t.time >= c.duration {
        return Err("Move the playhead inside the composition.".into());
    }
    if !(1..=16_777_216).contains(&(u64::from(c.width) * u64::from(c.height))) {
        return Err("Choose a composition with 1 to 16,777,216 pixels.".into());
    }
    let s = &t.project.settings;
    if s.working_space.is_some() && s.output_space.unwrap_or(ColorSpace::Srgb) != ColorSpace::Srgb || s.working_space.is_none() && s.working_gamma_24() {
        return Err("Use sRGB output or unmanaged working gamma 2.2 for this still.".into());
    }
    Ok(format!(
        "{} (#{}) · revision {} · tick {} ({:.6} s) · {} × {}\nOne private CPU render · straight RGBA8 · {:?} · limit {} bytes",
        t.project.item(t.comp).ok_or("Missing composition.")?.name,
        t.comp.0,
        t.revision,
        t.time.0,
        t.time.seconds(),
        c.width,
        c.height,
        settings.profile,
        settings.max_bytes
    ))
}

#[derive(Clone, PartialEq)]
pub struct Destination {
    target: LayerTarget,
    path: PathBuf,
    directory: (u64, u64),
}

impl Destination {
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn verify(&self) -> Result<(), String> {
        if local_directory(&self.path)? != self.directory {
            return Err("The destination folder changed. Choose a new file.".into());
        }
        Ok(())
    }
}

// Accept only existing, owner-controlled directories under the local home, on the
// startup data volume. No links, network homes, other mounts or shared write access.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn local_directory(path: &Path) -> Result<(u64, u64), String> {
    use std::os::unix::fs::MetadataExt;
    const DENIED: &str = "Choose a new .qoi file in a private folder under your local home on the startup disk.";
    let home = std::env::home_dir().filter(|p| p.is_absolute() && p.parent().is_some()).ok_or(DENIED)?;
    let parent = path.parent().ok_or(DENIED)?;
    let tail = parent.strip_prefix(&home).map_err(|_| DENIED)?;
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("qoi"))
        || path.to_str().is_none_or(|s| s.chars().any(char::is_control))
        || path.components().any(|c| matches!(c, std::path::Component::ParentDir))
        || path.as_os_str() != parent.join(path.file_name().ok_or(DENIED)?).as_os_str()
    {
        return Err(DENIED.into());
    }
    #[cfg(target_os = "macos")]
    let volume = "/System/Volumes/Data";
    #[cfg(target_os = "linux")]
    let volume = "/";
    #[cfg(target_os = "linux")]
    {
        let mounts = std::fs::read_to_string("/proc/self/mountinfo").map_err(|_| DENIED)?;
        let root = mounts.lines().rfind(|line| line.split_whitespace().nth(4) == Some("/"));
        if !matches!(root.and_then(|line| line.split_once(" - ")).and_then(|(_, fs)| fs.split_whitespace().next()), Some("ext4" | "xfs" | "btrfs" | "f2fs")) {
            return Err(DENIED.into());
        }
    }
    let dev = std::fs::metadata(volume).map_err(|_| DENIED)?.dev();
    let mut dir = home.clone();
    let mut meta = std::fs::symlink_metadata(&dir).map_err(|_| DENIED)?;
    let owner = meta.uid();
    for component in std::iter::once(None).chain(tail.iter().map(Some)) {
        if let Some(name) = component {
            dir.push(name);
            meta = std::fs::symlink_metadata(&dir).map_err(|_| DENIED)?;
        }
        if !meta.is_dir() || meta.dev() != dev || meta.uid() != owner || meta.mode() & 0o022 != 0 {
            return Err(DENIED.into());
        }
    }
    if parent.canonicalize().map_err(|_| DENIED)?.as_os_str() != parent.as_os_str() {
        return Err(DENIED.into());
    }
    Ok((dev, meta.ino()))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn local_directory(_: &Path) -> Result<(u64, u64), String> {
    Err("This platform cannot verify a local destination for QOI export.".into())
}

pub struct Review {
    grant: ToolGrant<Destination>,
    ticket: Ticket,
    destination: Destination,
    preview: Preview,
}

impl Review {
    pub fn thumbnail(&self) -> ([usize; 2], &[u8]) {
        self.preview.thumbnail()
    }

    pub fn receipt(&self) -> &Receipt {
        self.preview.receipt()
    }
}

fn pixels(mut image: Image, profile: Profile, stopped: impl Fn() -> bool) -> Result<Vec<u8>, String> {
    if profile == Profile::Linear {
        for chunk in image.data.chunks_mut(4096) {
            if stopped() {
                return Err("Render cancelled.".into());
            }
            for p in chunk {
                let a = p[3];
                if a > 0.0 {
                    for v in &mut p[..3] {
                        *v = srgb_to_linear((*v / a).clamp(0., 1.)) * a;
                    }
                }
            }
        }
    }
    Ok(image.to_rgba8())
}

impl Session {
    fn current_picture(&self, scene: &Scene) -> Result<Picture, String> {
        self.check_scene(scene, None)?;
        let Command::Picture(settings) = scene.offer.tool.command else { return Err("Choose a picture tool.".into()) };
        if self.command_gate.is_some() {
            return Err("Review the current package on the desktop.".into());
        }
        Ok(settings)
    }

    pub fn choose_picture(&self, scene: &Scene, path: PathBuf) -> Result<Destination, String> {
        self.current_picture(scene)?;
        let directory = local_directory(&path)?;
        match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
            Ok(_) => return Err("Choose a new file. The destination already exists.".into()),
        }
        Ok(Destination { target: scene.target.clone(), path, directory })
    }

    pub fn preview_picture(&self, scene: &Scene, destination: Destination, wake: impl FnOnce() + Send + 'static) -> Result<PreviewTask<Review>, String> {
        let settings = self.current_picture(scene)?;
        if destination.target != scene.target {
            return Err("Choose a destination for this frame.".into());
        }
        let grant = self.plugin_review.enable_tool(&scene.offer, destination.clone())?;
        let ticket = grant.begin(&self.plugin_review, &destination)?;
        let footage = self.review_footage();
        let expr = self.expr.clone();
        let opts = self.render_opts(RenderOpts { scale: 1., backend: Backend::Cpu, ..Default::default() });
        PreviewTask::start_reviewed(
            &scene.offer.status.digest,
            move |stop| {
                let request = grant.cancellation().for_request(stop.clone())?;
                let stopped = || request.is_cancelled() || ticket.is_cancelled();
                destination.verify()?;
                let t = &destination.target;
                let input = CancellableFootage { inner: footage.as_ref(), cancel: stop };
                let mut renderer = Renderer::new(&t.project, &input, opts);
                renderer.expr = expr.as_deref();
                let image = renderer.comp_frame_checked(t.comp, t.time)?;
                let c = t.project.comp(t.comp).ok_or("Missing composition.")?;
                if stopped() || (image.width, image.height) != (c.width, c.height) {
                    return Err("The full frame was unavailable or cancelled.".into());
                }
                let rgba = pixels(image, settings.profile, stopped)?;
                let frame = Frame { width: c.width, height: c.height, profile: settings.profile, rgba: &rgba };
                let preview = settings.preview(frame, &destination.path, stopped)?;
                if preview.receipt().destination != destination.path || stopped() {
                    return Err("Destination changed or preview cancelled.".into());
                }
                Ok(Review { grant, ticket, destination, preview })
            },
            wake,
        )
    }

    pub fn publish_picture(&self, scene: &Scene, review: Review, wake: impl Fn() + Send + Sync + 'static) -> Result<Publication, String> {
        self.current_picture(scene)?;
        let Review { grant, ticket, destination, preview } = review;
        if scene.target != destination.target {
            return Err("Review this frame again.".into());
        }
        grant.finish(&self.plugin_review, &destination, &ticket)?;
        // finish consumes and revokes the render scope. The explicit second click
        // authorizes a separate write scope for exactly the reviewed destination.
        let writer = self.plugin_review.enable_tool(&scene.offer, destination.clone())?;
        let write_ticket = writer.begin(&self.plugin_review, &destination)?;
        let cancelled = write_ticket.cancellation();
        let worker = destination.clone();
        let task = PreviewTask::start_interruptible(
            move |stop| {
                worker.verify()?;
                preview.stage(|| stop.load(Ordering::Acquire) || cancelled.is_cancelled())
            },
            wake,
        )?;
        Ok(Publication { task, writer: Some(writer), write_ticket, destination, scene: scene.clone() })
    }
}

pub struct Publication {
    task: PreviewTask<craft_plugin_review::picture::Staged>,
    writer: Option<ToolGrant<Destination>>,
    write_ticket: Ticket,
    destination: Destination,
    scene: Scene,
}

impl Publication {
    pub fn poll(&mut self, session: &Session) -> Option<Result<Receipt, String>> {
        let writer = self.writer.as_ref()?;
        if let Err(error) = session.current_picture(&self.scene).and_then(|_| writer.check(&session.plugin_review, &self.destination)) {
            writer.cancel();
            return Some(Err(error));
        }
        let staged = self.task.poll()?;
        let writer = self.writer.take()?;
        Some(staged.and_then(|file| {
            self.destination.verify()?;
            // Only the terminal poll rechecks the file or suite. Spending the
            // write grant stops the worker ticket after staging is complete.
            writer.finish(&session.plugin_review, &self.destination, &self.write_ticket)?;
            file.publish()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_plugin_review::tool::Tool;
    use serde_json::json;
    use std::sync::mpsc;

    #[test]
    fn linear_conversion_unpremultiplies_before_decoding_and_preserves_alpha() {
        let mut image = Image::new(2, 1);
        image.data[0] = [0.25, 0.0, 0.5, 0.5];
        let encoded = image.to_rgba8();
        let linear = pixels(image, Profile::Linear, || false).unwrap();
        assert_eq!(encoded, [128, 0, 255, 128, 0, 0, 0, 0]);
        assert_eq!(linear, [55, 0, 255, 128, 0, 0, 0, 0]);
        assert!(pixels(Image::new(1, 1), Profile::Linear, || true).is_err());
    }

    fn fixture() -> Session {
        let mut s = Session::default();
        s.execute("comp.new", json!({"name":"Still","width":64,"height":48,"duration":3,"frameRate":30})).unwrap();
        s.execute("layer.newSolid", json!({"width":16,"height":16})).unwrap();
        s.state.selected_layers.clear();
        let tool = Tool {
            schema: "craft.tool.1".into(),
            id: "studio.example.proof-frame".into(),
            title: "Proof Frame".into(),
            version: [1, 0, 0],
            command: Command::Picture(Picture { profile: Profile::Srgb, max_bytes: 67108864 }),
        };
        s.plugin_review_import(&tool.pack().unwrap()).unwrap();
        s
    }

    #[test]
    fn still_requires_its_own_grant_and_exact_frame_and_import() {
        let mut s = fixture();
        let scene = s.scene_offer().unwrap();
        assert!(s.enable_scene(&scene).is_err());
        assert!(s.choose_picture(&scene, "relative.qoi".into()).is_err());
        s.set_time(Tick::from_seconds_f64(1.));
        assert!(s.current_picture(&scene).is_err());
        let scene = s.scene_offer().unwrap();
        s.plugin_review_import(&scene.offer.tool.pack().unwrap()).unwrap();
        assert!(s.current_picture(&scene).is_err());
        let scene = s.scene_offer().unwrap();
        s.footage_reloads.fetch_add(1, Ordering::Release);
        assert!(s.current_picture(&scene).is_err());
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn review_and_commit_one_still_without_overwriting_or_editing() {
        use std::{sync::Arc, time::Duration};
        let mut s = fixture();
        let dir = tempfile::tempdir_in(std::env::home_dir().unwrap()).unwrap();
        let path = dir.path().join("still.qoi");
        let project = s.project.clone();
        let scene = s.scene_offer().unwrap();
        let prepare = |s: &Session| {
            let destination = s.choose_picture(&scene, path.clone()).unwrap();
            let (wake, rx) = mpsc::channel();
            let task = s
                .preview_picture(&scene, destination, move || {
                    let _ = wake.send(());
                })
                .unwrap();
            rx.recv_timeout(Duration::from_secs(30)).unwrap();
            let review = task.poll().unwrap().unwrap();
            assert!(!path.exists());
            assert_eq!((review.receipt().width, review.receipt().height), (64, 48));
            let rgba = s.render_rgba8_alpha(scene.target.comp, scene.target.time, 0, true).unwrap().2;
            let Command::Picture(settings) = scene.offer.tool.command else { panic!() };
            let expected = settings.preview(Frame { width: 64, height: 48, profile: Profile::Srgb, rgba: &rgba }, &path, || false).unwrap();
            assert_eq!(review.preview.bytes(), expected.bytes());
            review
        };
        let write = |s: &Session, review| {
            let (wake, rx) = mpsc::channel();
            let job = s
                .publish_picture(&scene, review, move || {
                    let _ = wake.send(());
                })
                .unwrap();
            (job, rx)
        };
        let finish = |s: &Session, mut job: Publication, rx: mpsc::Receiver<()>| loop {
            rx.recv_timeout(Duration::from_secs(30)).unwrap();
            if let Some(result) = job.poll(s) {
                break result;
            }
        };

        let cancelled = prepare(&s);
        cancelled.grant.cancel();
        assert!(s.publish_picture(&scene, cancelled, || {}).is_err());
        let (job, rx) = write(&s, prepare(&s));
        rx.recv_timeout(Duration::from_secs(30)).unwrap();
        drop(job);
        assert!(!path.exists());

        let review = prepare(&s);
        std::fs::write(&path, b"competitor").unwrap();
        let (job, rx) = write(&s, review);
        assert!(finish(&s, job, rx).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"competitor");
        std::fs::remove_file(&path).unwrap();

        let review = prepare(&s);
        let expected = review.preview.bytes().to_vec();
        let (job, rx) = write(&s, review);
        let saved = finish(&s, job, rx).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), expected);
        assert_eq!(saved.destination, path);
        assert!(Arc::ptr_eq(&s.project, &project));

        std::fs::remove_file(&path).unwrap();
        let (mut job, rx) = write(&s, prepare(&s));
        rx.recv_timeout(Duration::from_secs(30)).unwrap();
        s.set_time(Tick::from_seconds_f64(1.));
        assert!(job.poll(&s).unwrap().is_err());
        drop(job);
        assert!(!path.exists());
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn staged_publication(s: &Session, path: &Path) -> Publication {
        let scene = s.scene_offer().unwrap();
        let destination = s.choose_picture(&scene, path.to_owned()).unwrap();
        let (wake, ready) = mpsc::channel();
        let rendered = wake.clone();
        let task = s
            .preview_picture(&scene, destination, move || {
                let _ = rendered.send(());
            })
            .unwrap();
        ready.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        let publication = s
            .publish_picture(&scene, task.poll().unwrap().unwrap(), move || {
                let _ = wake.send(());
            })
            .unwrap();
        ready.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        assert!(!path.exists());
        publication
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn repacking_a_suite_after_staging_refuses_publication_even_when_the_member_is_unchanged() {
        use craft_plugin_review::{card::Card, library::Catalog, suite::Suite};
        let mut s = fixture();
        let dir = tempfile::tempdir_in(std::env::home_dir().unwrap()).unwrap();
        let path = dir.path().join("pending.qoi");
        let source = dir.path().join("proof.craftplugin");
        let tool = s.scene_offer().unwrap().offer.tool;
        let members = [tool.pack().unwrap(), Card::guest().pack().unwrap()];
        let pack = |title| Suite::build("studio.example.proof", title, [1, 0, 0], &members).unwrap();
        std::fs::write(&source, pack("Original")).unwrap();
        let catalog = Catalog::scan(dir.path(), || false).unwrap();
        let entry = catalog.entries.iter().find(|e| e.descriptor.status.id == tool.id).unwrap();
        s.plugin_review_entry(entry).unwrap();
        let mut publication = staged_publication(&s, &path);
        std::fs::write(&source, pack("Repacked")).unwrap();
        assert!(publication.poll(&s).unwrap().is_err());
        assert!(publication.write_ticket.is_cancelled());
        assert!(!path.exists());
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn close_after_staging_cannot_publish_the_file() {
        let mut s = fixture();
        let dir = tempfile::tempdir_in(std::env::home_dir().unwrap()).unwrap();
        let path = dir.path().join("pending.qoi");
        let mut closed = staged_publication(&s, &path);
        s.execute("file.closeProject", json!({})).unwrap();
        assert!(closed.write_ticket.is_cancelled());
        assert!(closed.poll(&s).unwrap().is_err());
        drop(closed);
        assert!(!path.exists());
        assert!(dir.path().read_dir().unwrap().next().is_none());
    }
}
