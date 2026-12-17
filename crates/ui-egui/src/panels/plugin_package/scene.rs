mod picture;
use super::{Act, EffectcraftApp, blocked, tr};
use effectcraft_engine::commands::plugin_review::{
    PreviewTask,
    scene::{Permission, Preview, Scene},
};

pub(crate) struct Dialog {
    picture: picture::State,
    title: String,
    scene: Result<Scene, String>,
    permission: Option<Permission>,
    pending: Option<PreviewTask<Preview>>,
    shown: Option<Preview>,
    bounds: egui::Rect,
    index: usize,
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
            picture: picture::State::default(),
            title,
            scene,
            permission: None,
            pending: None,
            shown: None,
            bounds: egui::Rect::NOTHING,
            index: 0,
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
            self.pending = None;
            self.picture = picture::State::default();
            self.scene = Err(e);
        }
        let scene = match &self.scene {
            Ok(s) => s,
            Err(e) => {
                if ui.button(tr("Review Again")).clicked() {
                    *act = Some(Act::ReviewAgain);
                }
                return Some(e.clone());
            }
        };

        ui.label(&scene.description);
        if scene.is_picture() {
            return self.picture.show(app, ui, act, scene);
        }
        if scene.needs_file() {
            let import = ui.button(tr("Choose and Read Path File")).clicked();
            let export = ui.button(tr("Choose New File for Selected Masks")).clicked();
            if (import || export) && !blocked(app) {
                *act = Some(Act::ChooseArt(export));
            }
            return None;
        }
        if self.permission.is_none() {
            let enable = ui.button(tr("Enable for This Selection"));
            app.auto.add("dialog.pluginPackage.scene.enable", enable.rect, "Enable for This Selection");
            if enable.clicked() && !blocked(app) {
                match app.session.enable_scene(scene) {
                    Ok(p) => {
                        self.permission = Some(p);
                        self.error = None;
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            if self.error.is_some() && ui.button(tr("Review Again")).clicked() {
                *act = Some(Act::ReviewAgain);
            }
            return self.error.clone();
        }
        ui.strong(tr("Enabled for this selection"));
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
                    self.index = preview.frames().len() / 2;
                    self.shown = Some(preview);
                }
                Err(e) => self.error = Some(e),
            }
        }
        if self.pending.is_some() {
            ui.label(tr("Preparing preview…"));
        } else if let Some(preview) = &self.shown {
            ui.label(&preview.summary);
            ui.add(egui::Slider::new(&mut self.index, 0..=preview.frames().len().saturating_sub(1)).text(tr("Preview sample")));
            let frame = preview.frames().get(self.index)?;
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 150.), egui::Sense::hover());
            let scale = ((rect.width() - 12.) / self.bounds.width().max(1.)).min((rect.height() - 12.) / self.bounds.height().max(1.));
            let color = ui.visuals().text_color();
            for line in &frame.lines {
                let mut previous = None;
                for &[x, y] in line {
                    let point = rect.center() + (egui::pos2(x as f32, y as f32) - self.bounds.center()) * scale;
                    if let Some(start) = previous {
                        ui.painter().line_segment([start, point], egui::Stroke::new(1.5, color));
                    }
                    ui.painter().circle_filled(point, 2.5, color);
                    previous = Some(point);
                }
            }
            if !frame.particles.is_empty() {
                let canvas = egui::Rect::from_center_size(rect.center(), self.bounds.size() * scale);
                let painter = ui.painter().with_clip_rect(rect.intersect(canvas));
                for &([x, y], radius, opacity) in &frame.particles {
                    let point = rect.center() + (egui::pos2(x as f32, y as f32) - self.bounds.center()) * scale;
                    painter.circle_filled(point, radius * scale, color.gamma_multiply(opacity));
                }
            }
            ui.label(format!("{:.4} s · {}", frame.seconds, frame.detail));
            let apply = ui.button(tr(scene.apply_label()));
            app.auto.add("dialog.pluginPackage.scene.apply", apply.rect, scene.apply_label());
            if apply.clicked() && !blocked(app) {
                *act = Some(Act::Apply);
            }
        } else {
            let preview = ui.button(tr("Preview Scene"));
            app.auto.add("dialog.pluginPackage.scene.preview", preview.rect, "Preview Scene");
            if preview.clicked() && !blocked(app) {
                let ctx = ui.ctx().clone();
                self.error = None;
                match app.session.preview_scene(self.permission.as_ref()?, move || ctx.request_repaint()) {
                    Ok(task) => self.pending = Some(task),
                    Err(e) => self.error = Some(e),
                }
            }
        }
        self.error.clone()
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
        let preview = self.shown.take().ok_or("Preview first.")?;
        let permission = self.permission.take().ok_or("Enable first.")?;
        app.session.apply_scene(permission, preview)
    }
}
