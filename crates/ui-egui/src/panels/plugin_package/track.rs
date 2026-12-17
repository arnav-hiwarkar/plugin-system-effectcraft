use super::{Act, EffectcraftApp, PreviewTask, blocked, tr};
use effectcraft_engine::commands::plugin_review::track::{Offer, Region, Run, TrackExport, TrackPreview};
use std::path::PathBuf;

enum FileReview {
    Input(PathBuf),
    Preview(Box<TrackPreview>),
    Output(Box<TrackExport>),
}

pub(crate) struct Dialog {
    title: String,
    offer: Result<Offer, String>,
    alternative: Result<Offer, String>,
    position: bool,
    region: Region,
    run: Option<Run>,
    pending: Option<PreviewTask<Run>>,
    texture: Option<(usize, egui::TextureHandle)>,
    stabilized: Option<(usize, egui::TextureHandle)>,
    frame: usize,
    corner: usize,
    centers: [[i32; 2]; 4],
    progress: usize,
    file: Option<FileReview>,
    message: Option<String>,
}

impl Dialog {
    pub(super) fn new(title: String, offer: Result<Offer, String>, alternative: Result<Offer, String>) -> Self {
        let available = offer.as_ref().or(alternative.as_ref());
        let dimensions = available.map_or([32; 2], Offer::size);
        let size = dimensions.map(|v| v.min(384));
        let origin = std::array::from_fn(|i| (dimensions[i] - size[i]) / 2);
        let count = available.map_or(2, |o| o.limit().min(24));
        Self {
            title,
            offer,
            alternative,
            position: false,
            region: Region { origin, size, count },
            run: None,
            pending: None,
            texture: None,
            stabilized: None,
            frame: 0,
            corner: 0,
            centers: [[0; 2]; 4],
            progress: 0,
            file: None,
            message: None,
        }
    }

    pub(super) fn show(&mut self, app: &mut EffectcraftApp, ui: &mut egui::Ui, act: &mut Option<Act>) -> Option<String> {
        ui.strong(&self.title);
        if let Err(e) = self.panel(app, ui, act) {
            self.pending = None;
            self.file = None;
            self.run = None;
            self.texture = None;
            self.stabilized = None;
            self.offer = Err(e.clone());
            if ui.button(tr("Review Again")).clicked() {
                *act = Some(Act::ReviewAgain);
            }
            return Some(e);
        }
        None
    }

    pub(super) fn picked(&mut self, app: &EffectcraftApp, export: bool, paths: Result<Vec<String>, String>) {
        self.message = None;
        let result = paths.and_then(|paths| {
            let path = match paths.as_slice() {
                [] => return Ok(None),
                [p] if !p.is_empty() => PathBuf::from(p),
                _ => return Err(tr("Choose one track file.").to_string()),
            };
            if export {
                let run = self.run.as_ref().ok_or("Finish tracking first.")?;
                Ok(Some(FileReview::Output(Box::new(app.session.review_track_export(run, &path)?))))
            } else {
                Ok(Some(FileReview::Input(path)))
            }
        });
        match result {
            Ok(file) => self.file = file,
            Err(e) => self.message = Some(e),
        }
    }

    pub(super) fn save(&mut self, app: &EffectcraftApp) {
        if let Some(FileReview::Output(export)) = self.file.take()
            && let Some(run) = &self.run
        {
            self.message = Some(match app.session.save_track_file(run, *export) {
                Ok(digest) => format!("{} · SHA-256 {digest}", tr("Track saved")),
                Err(e) => e,
            });
        }
    }

    fn panel(&mut self, app: &mut EffectcraftApp, ui: &mut egui::Ui, act: &mut Option<Act>) -> Result<(), String> {
        if self.run.is_none()
            && self.pending.is_none()
            && self.file.is_none()
            && (self.position || self.alternative.is_ok() || self.offer.as_ref().is_ok_and(|o| !o.stabilizes()))
        {
            let label = if self.position { "Use Corner Pin" } else { "Use Position and Keep Initial Offset" };
            let switch = ui.button(tr(label));
            app.auto.add("dialog.pluginPackage.track.switch", switch.rect, label);
            if switch.clicked() && !blocked(app) {
                std::mem::swap(&mut self.offer, &mut self.alternative);
                self.position = !self.position;
                self.message = None;
            }
        }
        let offer = self.offer.as_ref().map_err(Clone::clone)?;
        app.session.check_tracking(offer)?;
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            return Ok(());
        }
        ui.label(&offer.description);
        if offer.writes_position() {
            ui.label(tr("The second layer follows the corrected four-point center from its current Position. End values hold outside the range."));
        }
        if let Some(msg) = &self.message {
            ui.label(msg);
        }
        if let Some(file) = &self.file {
            match file {
                FileReview::Input(path) => {
                    ui.label(path.display().to_string());
                    ui.label(tr("Read only this track for preview and recheck it on bake. No footage will be decoded."));
                    let read = ui.button(tr("Allow Track Read and Preview"));
                    app.auto.add("dialog.pluginPackage.track.read", read.rect, "Allow Track Read and Preview");
                    if read.clicked() && !blocked(app) {
                        self.file = Some(FileReview::Preview(Box::new(app.session.preview_track_file(offer.clone(), path)?)));
                        self.frame = 0;
                    }
                }
                FileReview::Preview(preview) => {
                    ui.label(preview.path().display().to_string());
                    ui.label(format!("SHA-256 {}", preview.digest()));
                    let track = preview.track();
                    let source = track.source();
                    ui.label(format!(
                        "{} {} · {} {}/{} fps · {} {} · {} {}",
                        tr("First source frame"),
                        source.first,
                        tr("Rate"),
                        source.rate[0],
                        source.rate[1],
                        tr("Frames"),
                        track.len(),
                        tr("Correction keys"),
                        track.keys().len()
                    ));
                    ui.label(format!("{} {:?} · {} {:?}", tr("Crop origin"), source.origin, tr("Crop size"), source.crop));
                    ui.add(egui::Slider::new(&mut self.frame, 0..=track.len() - 1).text(tr("Preview frame")));
                    let quad = preview.pins().get(self.frame).ok_or("Missing track frame.")?;
                    ui.label(format!("{} · {:.2?}", tr(if offer.writes_position() { "Tracked points" } else { "Corner Pin pixels" }), quad));
                    let [w, h] = source.size.map(|v| v as f32);
                    let scale = (ui.available_width() / w).min(145. / h);
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h) * scale, egui::Sense::hover());
                    ui.painter().rect_stroke(rect, 0., ui.visuals().widgets.noninteractive.bg_stroke, egui::StrokeKind::Inside);
                    paint(ui, rect, scale, quad.map(|[x, y]| [x - 0.5, y - 0.5]), 4);
                    ui.label(tr("Outline clipped to source bounds"));
                    ui.label(tr("Check that the track belongs to this footage. End values hold outside the range."));
                    if offer.writes_position() {
                        show_position(ui, offer, preview.pins(), self.frame)?;
                    }
                    let label = if offer.writes_position() { "Allow and Bake Imported Position" } else { "Allow and Bake Imported Corner Pin" };
                    let bake = ui.button(tr(label));
                    app.auto.add("dialog.pluginPackage.track.bake", bake.rect, label);
                    if bake.clicked() && !blocked(app) {
                        *act = Some(Act::Apply);
                    }
                }
                FileReview::Output(export) => {
                    ui.label(export.path().display().to_string());
                    ui.label(format!("SHA-256 {}", export.digest()));
                    ui.label(tr("Create this file with measurements and corrections only. Existing files are preserved."));
                    let save = ui.button(tr("Allow and Save Track"));
                    app.auto.add("dialog.pluginPackage.track.save", save.rect, "Allow and Save Track");
                    if save.clicked() && !blocked(app) {
                        *act = Some(Act::SaveTrack);
                    }
                }
            }
            if ui.button(tr("Back")).clicked() {
                self.file = None;
            }
            return Ok(());
        }
        if let Some(task) = &self.pending {
            let Some(result) = task.poll() else {
                ui.label(format!("{} / {} · {}", self.progress, self.region.count, tr("Tracking…")));
                return Ok(());
            };
            self.pending = None;
            let run = result?;
            self.progress = run.count();
            self.frame = self.progress.saturating_sub(1);
            self.run = Some(run);
        }
        let mut anchor = None;
        if let Some(run) = self.run.as_mut() {
            app.session.check_tracking_run(run)?;
            if !run.following() {
                let adjusting = run.needs_anchor().is_some();
                if let Some(msg) = run.needs_anchor() {
                    ui.label(format!("{} · {msg}", self.frame));
                } else {
                    ui.add(egui::Slider::new(&mut self.frame, 0..=run.count() - 1).text(tr("Preview frame")));
                }
                ui.horizontal(|ui| {
                    for (i, label) in ["Upper left", "Upper right", "Lower right", "Lower left"].iter().enumerate() {
                        ui.selectable_value(&mut self.corner, i, tr(label));
                    }
                });
                let [w, h] = self.region.size.map(|d| d as usize);
                if self.texture.as_ref().is_none_or(|(i, _)| *i != self.frame) {
                    let image = egui::ColorImage::from_gray([w, h], run.crop(self.frame).ok_or("Missing tracked crop.")?);
                    self.texture = Some((self.frame, ui.ctx().load_texture("tracking-crop", image, egui::TextureOptions::LINEAR)));
                }
                let (_, texture) = self.texture.as_ref().ok_or("Missing preview.")?;
                let size = egui::vec2(w as f32, h as f32);
                let scale = (ui.available_width() / size.x).min(186. / size.y);
                let response =
                    ui.add(egui::Image::new((texture.id(), size * scale)).alt_text(tr("Approved source crop with numbered features")).sense(if adjusting {
                        egui::Sense::click()
                    } else {
                        egui::Sense::hover()
                    }));
                let points = if adjusting {
                    let center = &mut self.centers[self.corner];
                    if response.clicked()
                        && let Some(pos) = response.interact_pointer_pos()
                    {
                        let p = (pos - response.rect.min) / scale;
                        *center = [(p.x as i32).clamp(5, w as i32 - 6), (p.y as i32).clamp(5, h as i32 - 6)];
                    }
                    ui.horizontal(|ui| {
                        ui.add(egui::Slider::new(&mut center[0], 5..=w as i32 - 6).text(tr("Feature X")));
                        ui.add(egui::Slider::new(&mut center[1], 5..=h as i32 - 6).text(tr("Feature Y")));
                    });
                    if !ui.button(tr("Confirm Four Points and Track")).clicked() || blocked(app) {
                        paint(ui, response.rect, scale, self.centers.map(|p| p.map(f64::from)), self.corner);
                        return Ok(());
                    }
                    anchor = Some(self.centers);
                    None
                } else {
                    let existing = run.correction(self.frame, self.corner);
                    let mut delta = existing.or_else(|| run.evaluated_offset(self.frame, self.corner)).unwrap_or_default();
                    let changed = ui
                        .horizontal(|ui| {
                            let x = ui.add(egui::Slider::new(&mut delta[0], -128.0..=128.0).text(tr("Offset X")));
                            let y = ui.add(egui::Slider::new(&mut delta[1], -128.0..=128.0).text(tr("Offset Y")));
                            x.changed() || y.changed()
                        })
                        .inner;
                    if ui.button(tr("Set Offset Key")).clicked() || changed {
                        run.correct(self.frame, self.corner, Some(delta))?;
                        self.stabilized = None;
                    } else if existing.is_some() && ui.button(tr("Remove Offset Key")).clicked() {
                        run.correct(self.frame, self.corner, None)?;
                        self.stabilized = None;
                    }
                    match run.features(self.frame) {
                        Ok((quad, label)) => {
                            ui.label(label);
                            if let Ok(output) = run.output(self.frame) {
                                ui.label(format!("{} · {:.1?}", tr(if offer.writes_position() { "Tracked points" } else { "Corner Pin pixels" }), output));
                            }
                            Some(quad)
                        }
                        Err(e) => {
                            ui.label(e);
                            None
                        }
                    }
                };
                if let Some(quad) = points {
                    paint(ui, response.rect, scale, quad, self.corner);
                }
                if !adjusting {
                    match run.pins() {
                        Err(e) => {
                            ui.label(e);
                        }
                        Ok(pins) => {
                            if offer.writes_position() {
                                show_position(ui, offer, &pins, self.frame)?;
                            }
                            if offer.stabilizes() {
                                if self.stabilized.as_ref().is_none_or(|(i, _)| *i != self.frame) {
                                    let (dims, bytes) = run.stabilized_crop(self.frame)?;
                                    let image = egui::ColorImage::from_rgba_unmultiplied(dims, &bytes);
                                    self.stabilized = Some((self.frame, ui.ctx().load_texture("stabilized-crop", image, egui::TextureOptions::LINEAR)));
                                }
                                if let Some((_, tex)) = &self.stabilized {
                                    ui.label(tr("Stabilized crop · transparent beyond the approved area"));
                                    ui.add(egui::Image::new((tex.id(), size * scale)).alt_text(tr("Stabilized luma preview")));
                                }
                            }
                            let export = ui.button(tr("Export Corrected Track…"));
                            app.auto.add("dialog.pluginPackage.track.export", export.rect, "Export Corrected Track");
                            if export.clicked() && !blocked(app) {
                                *act = Some(Act::ChooseTrack(true));
                            }
                            let label = if offer.writes_position() { "Bake Position" } else { "Bake Corner Pin" };
                            let apply = ui.button(tr(label));
                            app.auto.add("dialog.pluginPackage.track.apply", apply.rect, label);
                            if apply.clicked() && !blocked(app) {
                                *act = Some(Act::Apply);
                            }
                        }
                    }
                    return Ok(());
                }
            }
        } else {
            let import = ui.button(tr("Import Corrected Track…"));
            app.auto.add("dialog.pluginPackage.track.import", import.rect, "Import Corrected Track");
            if import.clicked() && !blocked(app) {
                *act = Some(Act::ChooseTrack(false));
            }
            ui.label(tr("The host can decode full frames. Only this raw luma crop goes to tracking. Baked keys hold their end values outside the range."));
            for (i, label) in ["Width", "Height"].iter().enumerate() {
                ui.add(egui::Slider::new(&mut self.region.size[i], 32..=offer.size()[i].min(1024)).text(tr(label)));
            }
            for (i, label) in ["Left", "Top"].iter().enumerate() {
                ui.add(egui::Slider::new(&mut self.region.origin[i], 0..=offer.size()[i] - self.region.size[i]).text(tr(label)));
            }
            ui.add(egui::Slider::new(&mut self.region.count, 2..=offer.limit()).text(tr("Frame count")));
            match offer.range(self.region) {
                Err(e) => {
                    ui.label(e);
                    return Ok(());
                }
                Ok(label) => {
                    ui.label(label);
                }
            }
            let label = if offer.writes_position() { "Allow Crop Reads and Reviewed Position" } else { "Allow Crop Reads and Reviewed Corner Pin" };
            let enable = ui.button(tr(label));
            app.auto.add("dialog.pluginPackage.track.enable", enable.rect, label);
            if !enable.clicked() || blocked(app) {
                return Ok(());
            }
            let [w, h] = self.region.size.map(|v| v as i32);
            self.centers = [[w / 4, h / 4], [3 * w / 4, h / 4], [3 * w / 4, 3 * h / 4], [w / 4, 3 * h / 4]];
            self.run = Some(app.session.enable_tracking(offer.clone(), self.region)?);
        }
        let ctx = ui.ctx().clone();
        self.pending = Some(app.session.tracking_step(self.run.take().ok_or("Missing approval.")?, anchor, move || ctx.request_repaint())?);
        Ok(())
    }

    pub(super) fn apply(&mut self, app: &mut EffectcraftApp) -> Result<(), String> {
        if let Some(FileReview::Preview(preview)) = self.file.take() {
            return app.session.apply_track_file(*preview);
        }
        app.session.apply_tracking(self.run.take().ok_or("Preview the track first.")?)
    }
}

fn show_position(ui: &mut egui::Ui, offer: &Offer, pins: &[[[f64; 2]; 4]], frame: usize) -> Result<(), String> {
    let path = offer.preview_positions(pins)?;
    let [x, y, _] = *path.get(frame).ok_or("Missing Position frame.")?;
    ui.label(format!("{} · X {x:.2} · Y {y:.2} · {} {}", tr("Position in composition pixels"), path.len(), tr("keys")));
    let mut min = [x, y];
    let mut max = min;
    for p in &path {
        for axis in 0..2 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    let span = [max[0] - min[0], max[1] - min[1]];
    if span.iter().all(|v| v.is_finite()) && span != [0., 0.] {
        ui.label(tr("Position path · fitted to motion · ring marks preview frame"));
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 56.), egui::Sense::hover());
        let scale = (f64::from(rect.width() - 12.) / span[0].max(1.)).min(44. / span[1].max(1.));
        let point = |p: &[f64; 3]| {
            let axis = |i: usize| ((p[i] - min[i] - span[i] * 0.5) * scale) as f32;
            rect.center() + egui::vec2(axis(0), axis(1))
        };
        let painter = ui.painter().with_clip_rect(rect);
        let color = ui.visuals().text_color();
        for pair in path.windows(2) {
            painter.line_segment([point(&pair[0]), point(&pair[1])], egui::Stroke::new(1.5, color));
        }
        painter.circle_stroke(point(&path[frame]), 4., egui::Stroke::new(2., color));
    }
    Ok(())
}

fn paint(ui: &egui::Ui, rect: egui::Rect, scale: f32, quad: [[f64; 2]; 4], corner: usize) {
    let painter = ui.painter().with_clip_rect(rect);
    let points = quad.map(|[x, y]| rect.min + egui::vec2(x as f32 + 0.5, y as f32 + 0.5) * scale);
    for (i, &p) in points.iter().enumerate() {
        let color = ui.visuals().text_color();
        painter.line_segment([p, points[(i + 1) % 4]], egui::Stroke::new(1.5, color));
        painter.circle_stroke(p, if i == corner { 7. } else { 4. }, egui::Stroke::new(2., color));
        painter.text(p, egui::Align2::LEFT_BOTTOM, (i + 1).to_string(), egui::TextStyle::Body.resolve(ui.style()), color);
    }
}
