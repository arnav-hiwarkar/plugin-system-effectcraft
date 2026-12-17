mod beats;
mod particles;
mod picture;
mod surface;
use super::{Act, EffectcraftApp, blocked, tr};
use effectcraft_engine::commands::plugin_review::{
    PreviewTask,
    scene::{FilterApply, Permission, Preview, Scene, VerifiedCue, VerifiedWipe},
};

pub(crate) struct Dialog {
    pub(super) saved_row: Option<(usize, std::path::PathBuf)>,
    beats: beats::Controls,
    particles: particles::Controls,
    picture: picture::State,
    title: String,
    scene: Result<Scene, String>,
    permission: Option<Permission>,
    reading: Option<PreviewTask<Scene>>,
    verifying: Option<PreviewTask<VerifiedCue>>,
    verified: Option<VerifiedCue>,
    approving: Option<PreviewTask<()>>,
    checking_filter: Option<FilterApply>,
    filter_applied: bool,
    checking_wipe: Option<PreviewTask<VerifiedWipe>>,
    verified_wipe: Option<VerifiedWipe>,
    pending: Option<PreviewTask<Preview>>,
    shown: Option<Preview>,
    bounds: egui::Rect,
    index: usize,
    wipe: Option<(usize, egui::TextureHandle)>,
    error: Option<String>,
}

impl Drop for Dialog {
    fn drop(&mut self) {
        if let Some(p) = &self.permission {
            p.cancel();
        }
    }
}

impl Dialog {
    pub(super) fn new(title: String, scene: Result<Scene, String>) -> Self {
        Self {
            saved_row: None,
            beats: beats::Controls::default(),
            particles: particles::Controls::default(),
            picture: picture::State::default(),
            title,
            scene,
            permission: None,
            reading: None,
            verifying: None,
            verified: None,
            approving: None,
            checking_filter: None,
            filter_applied: false,
            checking_wipe: None,
            verified_wipe: None,
            pending: None,
            shown: None,
            bounds: egui::Rect::NOTHING,
            index: 0,
            wipe: None,
            error: None,
        }
    }

    pub(super) fn show(&mut self, app: &mut EffectcraftApp, ui: &mut egui::Ui, act: &mut Option<Act>) -> Option<String> {
        ui.strong(&self.title);
        if let Ok(scene) = &self.scene
            && let Err(e) = app.session.check_scene(scene, self.permission.as_ref())
        {
            if let Some(p) = self.permission.take() {
                p.cancel();
            }
            self.shown = None;
            self.wipe = None;
            self.pending = None;
            self.approving = None;
            self.checking_filter = None;
            self.checking_wipe = None;
            self.verified_wipe = None;
            self.reading = None;
            self.verifying = None;
            self.verified = None;
            self.picture = picture::State::default();
            self.scene = Err(e);
        }
        if let Some(reading) = &self.reading {
            let Some(result) = reading.poll() else {
                ui.label(tr("Reading cue source…"));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
                return None;
            };
            self.reading = None;
            self.scene = result.and_then(|scene| {
                app.session.check_scene(&scene, None)?;
                Ok(scene)
            });
        }
        if blocked(app)
            && (self.checking_filter.is_some()
                || self.verifying.is_some()
                || self.verified.is_some()
                || self.approving.is_some()
                || self.checking_wipe.is_some()
                || self.verified_wipe.is_some())
        {
            self.approving = None;
            self.checking_filter = None;
            self.checking_wipe = None;
            self.verified_wipe = None;
            if let Some(p) = self.permission.take() {
                p.cancel();
            }
            self.verifying = None;
            self.verified = None;
            self.scene = Err(tr("Apply from the desktop dialog.").to_string());
        }
        if let Some(task) = &self.verifying {
            let Some(result) = task.poll() else {
                ui.label(tr("Checking cue source…"));
                return None;
            };
            self.verifying = None;
            match result {
                Ok(verified) => self.verified = Some(verified),
                Err(e) => {
                    if let Some(p) = self.permission.take() {
                        p.cancel();
                    }
                    self.scene = Err(e);
                }
            }
        }
        if let Some(task) = &mut self.checking_filter {
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.checking_filter = None;
                return None;
            }
            let Some(result) = task.poll(&mut app.session) else {
                ui.label(tr("Checking filter sources…"));
                return None;
            };
            self.checking_filter = None;
            match result {
                Ok(()) => {
                    self.filter_applied = true;
                    *act = Some(Act::Apply);
                    return None;
                }
                Err(e) => self.scene = Err(e),
            }
        }
        if let Some(task) = &self.checking_wipe {
            let Some(result) = task.poll() else {
                ui.label(tr("Checking both wipe files…"));
                return None;
            };
            self.checking_wipe = None;
            match result {
                Ok(verified) => self.verified_wipe = Some(verified),
                Err(e) => {
                    if let Some(p) = self.permission.take() {
                        p.cancel();
                    }
                    self.scene = Err(e);
                }
            }
        }
        if self.verified.is_some() || self.verified_wipe.is_some() {
            if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                *act = Some(Act::Apply);
            }
            return None;
        }
        if let Ok(scene) = &mut self.scene
            && let Some(result) = surface::controls(ui, scene)
        {
            if let Some(p) = self.permission.take() {
                p.cancel();
            }
            self.pending = None;
            self.shown = None;
            self.error = result.err();
            return self.error.clone();
        }
        let scene = match &self.scene {
            Ok(s) => s,
            Err(e) => {
                if self.saved_row.is_some() {
                    ui.label(tr("Cancel and inspect saved results again to start a new review."));
                } else if ui.button(tr("Review Again")).clicked() {
                    *act = Some(Act::ReviewAgain);
                }
                return Some(e.clone());
            }
        };

        if matches!(scene.surface_settings(), Some(effectcraft_engine::commands::plugin_review::scene::Surface::Lathe { .. })) {
            egui::ScrollArea::vertical().id_salt("lathe_review").max_height(120.).show(ui, |ui| {
                ui.label(&scene.description);
            });
        } else if scene.is_clone_keys() {
            egui::ScrollArea::vertical().id_salt("clone_keys_review").max_height(120.).show(ui, |ui| {
                ui.label(&scene.description);
            });
        } else {
            ui.label(&scene.description);
        }
        if scene.is_picture() {
            return self.picture.show(app, ui, act, scene);
        }
        if let Some(kind) = scene.needs_cue() {
            let pick = ui.button(tr(kind.choose_label()));
            app.auto.add("dialog.pluginPackage.scene.cue", pick.rect, kind.choose_label());
            if pick.clicked() && !blocked(app) {
                *act = Some(Act::ChooseCue(kind));
            }
            return None;
        }
        if scene.needs_file() {
            let import = ui.button(tr("Choose and Read Path File")).clicked();
            let export = ui.button(tr("Choose New File for Selected Masks")).clicked();
            if (import || export) && !blocked(app) {
                *act = Some(Act::ChooseArt(export));
            }
            return None;
        }
        let emitter = scene.particle_defaults();
        if let Some(defaults) = emitter
            && self.particles.edit(ui, defaults)
        {
            if let Some(p) = self.permission.take() {
                p.cancel();
            }
            self.pending = None;
            self.shown = None;
            self.error = None;
        }
        if self.permission.is_none() {
            let label = if emitter.is_some() {
                "Enable This Source and Motion"
            } else if scene.is_reveal() {
                "Approve This Source and Its Masks"
            } else if scene.is_shake() {
                "Enable Shake Keys Only"
            } else if scene.is_lighting() {
                "Enable for This Material and Composition"
            } else if scene.upgrades_surface() {
                "Enable Upgrade for This Mesh"
            } else if scene.regenerates_surface() {
                "Enable for This Mesh"
            } else if scene.is_duplicate() || scene.is_surface() || scene.is_delivery() || scene.is_guides() {
                "Enable for This Composition"
            } else if scene.cue_kind().is_some() {
                "Enable for This File and Composition"
            } else {
                "Enable for This Selection"
            };
            let enable = ui.button(tr(label));
            app.auto.add("dialog.pluginPackage.scene.enable", enable.rect, label);
            let change_blur = scene.is_shake() && {
                let label = "Enable Shake Keys and Blur Change";
                let blur = ui.button(tr(label));
                app.auto.add("dialog.pluginPackage.scene.enableBlur", blur.rect, label);
                blur.clicked()
            };
            if (enable.clicked() || change_blur) && !blocked(app) {
                let result = if let Some((index, path)) = &self.saved_row {
                    app.saved_plugins
                        .as_ref()
                        .ok_or_else(|| tr("Inspect saved results again.").to_owned())
                        .and_then(|inventory| inventory.enable(*index, path, &app.session, app.plugin_library.report(), scene))
                } else if let Some(motion) = self.particles.motion.filter(|_| emitter.is_some()) {
                    app.session.enable_particles(scene, motion)
                } else if change_blur {
                    app.session.enable_shake_with_blur_change(scene)
                } else {
                    app.session.enable_scene(scene)
                };
                match result {
                    Ok(p) => {
                        self.permission = Some(p);
                        self.error = None;
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            if self.error.is_some() && self.saved_row.is_none() && ui.button(tr("Review Again")).clicked() {
                *act = Some(Act::ReviewAgain);
            }
            return self.error.clone();
        }
        ui.strong(tr(if emitter.is_some() {
            "Enabled for this source and motion"
        } else if scene.is_reveal() {
            "Approved for this source and its masks"
        } else if scene.is_shake() {
            if self.permission.as_ref()?.changes_blur() { "Enabled for shake keys and the displayed blur change" } else { "Enabled for shake keys only" }
        } else if scene.is_lighting() {
            "Enabled for the selected material and composition lights"
        } else if scene.regenerates_surface() {
            "Enabled for the selected mesh"
        } else if scene.is_duplicate() || scene.is_surface() || scene.is_delivery() || scene.is_guides() {
            "Enabled for this composition"
        } else if scene.cue_kind().is_some() {
            "Enabled for this file and composition"
        } else {
            "Enabled for this selection"
        }));
        if let Some(task) = &self.approving {
            let Some(result) = task.poll() else {
                ui.label(tr("Checking approved wipe file…"));
                return None;
            };
            self.approving = None;
            if let Err(e) = result {
                self.error = Some(e);
            }
        }
        if let Some(approved) = self.permission.as_ref()?.wipe_approvals()
            && approved != [true, true]
        {
            for (index, label, id) in
                [(0, "Approve Outgoing File", "dialog.pluginPackage.scene.outgoing"), (1, "Approve Incoming File", "dialog.pluginPackage.scene.incoming")]
            {
                if approved[index] {
                    ui.label(tr(if index == 0 { "Outgoing file approved" } else { "Incoming file approved" }));
                    continue;
                }
                let button = ui.button(tr(label));
                app.auto.add(id, button.rect, label);
                if button.clicked() && !blocked(app) {
                    let ctx = ui.ctx().clone();
                    self.error = None;
                    match app.session.approve_wipe_input(self.permission.as_ref()?, index, move || ctx.request_repaint()) {
                        Ok(task) => self.approving = Some(task),
                        Err(e) => self.error = Some(e),
                    }
                    break;
                }
            }
            return self.error.clone();
        }
        if let Some(result) = self.pending.as_ref().and_then(PreviewTask::poll) {
            self.pending = None;
            match result {
                Ok(preview) => {
                    self.bounds = egui::Rect::NOTHING;
                    for f in preview.frames() {
                        for &[x, y] in f.lines.iter().flatten() {
                            self.bounds.extend_with(egui::pos2(x as f32, y as f32));
                        }
                    }
                    self.index = if emitter.is_some() {
                        self.particles.index_bake(scene, &preview, self.bounds)
                    } else if scene.upgrades_surface() {
                        preview.frames().len() * 3 / 4
                    } else {
                        preview.frames().len() / 2
                    };
                    self.shown = Some(preview);
                }
                Err(e) => self.error = Some(e),
            }
        }
        if scene.is_beats() && self.pending.is_none() && self.beats.show(ui) {
            self.shown = None;
            self.error = None;
        }
        if self.pending.is_some() {
            ui.label(tr("Preparing preview…"));
        } else if let Some(preview) = &self.shown {
            ui.label(&preview.summary);
            if emitter.is_some() {
                self.particles.seek(ui, &mut self.index, preview.frames().len().saturating_sub(1));
            } else if scene.upgrades_surface() {
                let views = preview.frames().len() / 2;
                if views == 0 {
                    return Some(tr("Missing preview sample.").to_string());
                }
                let mut angle = self.index % views;
                let mut proposed = self.index >= views;
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut proposed, false, tr("Saved geometry"));
                    ui.selectable_value(&mut proposed, true, tr("Proposed geometry"));
                    ui.add(egui::Slider::new(&mut angle, 0..=views - 1).text(tr("Viewing angle")));
                });
                self.index = if proposed { views + angle } else { angle };
            } else if !scene.is_duplicate() && !scene.is_delivery() && !scene.is_guides() && !scene.is_mix() {
                ui.add(egui::Slider::new(&mut self.index, 0..=preview.frames().len().saturating_sub(1)).text(tr("Preview sample")));
            }
            let frame = preview.frames().get(self.index);
            if let (Some(frame), Some((size, rgba))) = (frame, preview.wipe_image(self.index)) {
                if self.wipe.as_ref().map(|(index, _)| *index) != Some(self.index) {
                    let image = egui::ColorImage::from_rgba_unmultiplied(size, rgba);
                    self.wipe = Some((self.index, ui.ctx().load_texture("wipe-preview", image, egui::TextureOptions::LINEAR)));
                }
                if let Some((_, texture)) = &self.wipe {
                    ui.add(egui::Image::from_texture(texture).alt_text(frame.detail.clone()));
                }
            } else if let Some(frame) = frame.filter(|_| scene.cue_kind().is_none()) {
                let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 150.), egui::Sense::hover());
                if emitter.is_some() {
                    crate::a11y::graphic(ui, response.id.with("particle_centers"), rect, &format!("{} · {}", tr("Particle positions"), frame.detail));
                } else if scene.upgrades_surface() {
                    crate::a11y::graphic(
                        ui,
                        response.id.with("surface_upgrade"),
                        rect,
                        &format!("{} · {} · {}", tr("Surface wireframe"), frame.detail, preview.summary),
                    );
                }
                let scale = ((rect.width() - 12.) / self.bounds.width().max(1.)).min((rect.height() - 12.) / self.bounds.height().max(1.));
                let color = ui.visuals().text_color();
                for line in &frame.lines {
                    let mut previous = None;
                    for &[x, y] in line {
                        let point = rect.center() + (egui::pos2(x as f32, y as f32) - self.bounds.center()) * scale;
                        if let Some(start) = previous {
                            ui.painter().line_segment([start, point], egui::Stroke::new(1.5, color));
                        }
                        if !scene.is_surface() && !scene.is_guides() {
                            ui.painter().circle_filled(point, 2.5, color);
                        }
                        previous = Some(point);
                    }
                }
                if !frame.particles.is_empty() {
                    let canvas = egui::Rect::from_center_size(rect.center(), self.bounds.size() * scale);
                    let painter = ui.painter().with_clip_rect(rect.intersect(canvas));
                    // Keep actual radii and fades. A separate ring locates the
                    // center reported in the readout even for subpixel dots.
                    if let Some(([x, y], _, _)) = frame.particles.first() {
                        let center = rect.center() + (egui::pos2(*x as f32, *y as f32) - self.bounds.center()) * scale;
                        if canvas.contains(center) {
                            painter.circle_stroke(center, 5., egui::Stroke::new(1., color));
                        }
                    }
                    for &([x, y], radius, opacity) in &frame.particles {
                        let point = rect.center() + (egui::pos2(x as f32, y as f32) - self.bounds.center()) * scale;
                        painter.circle_filled(point, radius * scale, color.gamma_multiply(opacity));
                    }
                }
            }
            if let Some(frame) = frame {
                if emitter.is_some() {
                    egui::ScrollArea::vertical().id_salt("particle_events").max_height(48.).show(ui, |ui| {
                        ui.label(format!("{:.4} s · {}", frame.seconds, frame.detail));
                    });
                } else if scene.is_guides() {
                    ui.label(&frame.detail);
                } else {
                    ui.label(format!("{:.4} s · {}", frame.seconds, frame.detail));
                }
            } else if !scene.is_delivery() && !scene.is_duplicate() {
                return Some(tr("Missing preview sample.").to_string());
            }
            let apply = ui.button(tr(scene.apply_label()));
            app.auto.add("dialog.pluginPackage.scene.apply", apply.rect, scene.apply_label());
            if apply.clicked() && !blocked(app) {
                if preview.needs_filter_check() {
                    let ctx = ui.ctx().clone();
                    match app.session.apply_filter(self.permission.take()?, self.shown.take()?, move || ctx.request_repaint()) {
                        Ok(task) => self.checking_filter = Some(task),
                        Err(e) => self.error = Some(e),
                    }
                } else if self.permission.as_ref()?.wipe_approvals().is_some() {
                    let ctx = ui.ctx().clone();
                    match app.session.verify_wipe(self.permission.as_ref()?, self.shown.take()?, move || ctx.request_repaint()) {
                        Ok(task) => self.checking_wipe = Some(task),
                        Err(e) => self.error = Some(e),
                    }
                } else if scene.cue_kind().is_some() {
                    let ctx = ui.ctx().clone();
                    match app.session.verify_scene_cue(self.permission.as_ref()?, self.shown.take()?, move || ctx.request_repaint()) {
                        Ok(task) => self.verifying = Some(task),
                        Err(e) => self.error = Some(e),
                    }
                } else {
                    *act = Some(Act::Apply);
                }
            }
        } else {
            let label = if scene.is_duplicate() {
                "Preview Dependency Plan"
            } else if scene.is_clone_keys() {
                "Preview Key Copies"
            } else if scene.is_mix() {
                "Preview Layer Blend"
            } else if scene.is_lighting() {
                "Preview Lights and Material"
            } else if scene.is_wipe() {
                "Preview Wipe"
            } else if scene.is_delivery() {
                "Preview Queue Settings"
            } else if scene.is_guides() {
                "Preview Guides"
            } else if scene.cue_kind().is_some() {
                "Preview Cues"
            } else {
                "Preview Scene"
            };
            let preview = ui.button(tr(label));
            app.auto.add("dialog.pluginPackage.scene.preview", preview.rect, label);
            if preview.clicked() && !blocked(app) {
                let ctx = ui.ctx().clone();
                self.error = None;
                match app.session.preview_scene_with_beats(self.permission.as_ref()?, self.beats.options.clone(), move || ctx.request_repaint()) {
                    Ok(task) => self.pending = Some(task),
                    Err(e) => self.error = Some(e),
                }
            }
        }
        self.error.clone()
    }

    pub(super) fn picked_cue(&mut self, app: &EffectcraftApp, paths: Result<Vec<String>, String>) {
        match paths.and_then(|paths| {
            let [path] = paths.as_slice() else { return Err(tr("Choose one file to continue.").to_string()) };
            app.session.choose_scene_cue(self.scene.clone()?, path.into(), || {})
        }) {
            Ok(task) => self.reading = Some(task),
            Err(e) => self.scene = Err(e),
        }
    }

    pub(super) fn picked(&mut self, app: &EffectcraftApp, export: bool, paths: Result<Vec<String>, String>) {
        self.scene = paths.and_then(|paths| {
            let [path] = paths.as_slice() else { return Err(tr("Choose one file to continue.").to_string()) };
            app.session.choose_scene_art(self.scene.clone()?, path.into(), export)
        });
    }

    pub(super) fn apply(&mut self, app: &mut EffectcraftApp) -> Result<(), String> {
        if blocked(app) {
            return Err("Apply from the desktop dialog.".into());
        }
        if self.filter_applied {
            return Ok(());
        }
        if let Some(verified) = self.verified_wipe.take() {
            return app.session.apply_verified_wipe(self.permission.take().ok_or("Enable first.")?, verified);
        }
        if let Some(verified) = self.verified.take() {
            return app.session.apply_verified_cue(self.permission.take().ok_or("Enable first.")?, verified);
        }
        let preview = self.shown.take().ok_or("Preview first.")?;
        let permission = self.permission.take().ok_or("Enable first.")?;
        app.session.apply_scene(permission, preview)
    }
}
