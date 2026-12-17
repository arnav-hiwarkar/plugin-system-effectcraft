use super::{Act, Dialog, EffectcraftApp, PreviewTask, Scene, blocked, tr};
use effectcraft_engine::commands::plugin_review::scene::picture::{Destination, Publication, Receipt, Review};

#[derive(Default)]
pub(super) enum State {
    #[default]
    Choose,
    Selected(Box<Destination>),
    Rendering(PreviewTask<Review>),
    Ready(Box<Review>, egui::TextureHandle),
    Writing(Box<Publication>),
    Saved(Receipt),
    Failed(String),
}

impl Dialog {
    pub(in crate::panels::plugin_package) fn picked_picture(&mut self, app: &EffectcraftApp, paths: Result<Vec<String>, String>) {
        let result = paths.and_then(|paths| {
            let [path] = paths.as_slice() else { return Err(tr("Choose one new QOI file.").to_string()) };
            let scene = self.scene.as_ref().map_err(Clone::clone)?;
            app.session.choose_picture(scene, path.into())
        });
        self.picture = match result {
            Ok(dest) => State::Selected(Box::new(dest)),
            Err(e) => State::Failed(e),
        };
    }
}

fn receipt(ui: &mut egui::Ui, r: &Receipt) {
    ui.label(r.destination.display().to_string());
    ui.label(format!("{} × {} · {:?} · {} {}", r.width, r.height, r.profile, r.size, tr("bytes")));
    ui.label(egui::RichText::new(format!("SHA-256 {}", r.sha256)).monospace());
}

impl State {
    pub(super) fn show(&mut self, app: &EffectcraftApp, ui: &mut egui::Ui, act: &mut Option<Act>, scene: &Scene) -> Option<String> {
        if blocked(app) {
            *self = Self::Failed(tr("Review the frame again from the desktop.").to_string());
        }
        let already_shown = matches!(self, Self::Ready(..));
        match self {
            Self::Rendering(task) => {
                if let Some(result) = task.poll() {
                    *self = match result {
                        Ok(review) => {
                            let (size, rgba) = review.thumbnail();
                            let image = egui::ColorImage::from_rgba_unmultiplied(size, rgba);
                            let texture = ui.ctx().load_texture("picture-proof", image, egui::TextureOptions::LINEAR);
                            Self::Ready(Box::new(review), texture)
                        }
                        Err(e) => Self::Failed(e),
                    };
                }
            }
            Self::Writing(job) => {
                if let Some(result) = job.poll(&app.session) {
                    *self = match result {
                        Ok(saved) => Self::Saved(saved),
                        Err(e) => Self::Failed(e),
                    };
                }
            }
            _ => {}
        }
        match self {
            Self::Choose => {
                ui.label(tr("Use a private folder in your local home on the startup disk. Choose a filename that does not exist."));
                if ui.button(tr("Choose New QOI File…")).clicked() && !blocked(app) {
                    *act = Some(Act::ChoosePicture);
                }
            }
            Self::Selected(destination) => {
                ui.label(destination.path().display().to_string());
                ui.label(tr("Allow access to this composition frame for a private preview. No file will be written yet."));
                if ui.button(tr("Allow and Render This Frame")).clicked() && !blocked(app) {
                    let ctx = ui.ctx().clone();
                    *self = match app.session.preview_picture(scene, (**destination).clone(), move || ctx.request_repaint()) {
                        Ok(task) => Self::Rendering(task),
                        Err(e) => Self::Failed(e),
                    };
                }
            }
            Self::Rendering(_) => {
                ui.label(tr("Rendering one frame and preparing the QOI preview…"));
            }
            Self::Ready(review, texture) => {
                ui.add(egui::Image::from_texture(&*texture).max_size(egui::vec2(456., 220.)));
                ui.strong(tr("Review before saving"));
                receipt(ui, review.receipt());
                if ui.button(tr("Write Reviewed QOI to New File")).clicked() && already_shown && !blocked(app) {
                    let Self::Ready(review, _) = std::mem::take(self) else { return None };
                    let ctx = ui.ctx().clone();
                    *self = match app.session.publish_picture(scene, *review, move || ctx.request_repaint()) {
                        Ok(job) => Self::Writing(Box::new(job)),
                        Err(e) => Self::Failed(e),
                    };
                }
            }
            Self::Writing(_) => {
                ui.label(tr("Writing QOI… Cancellation cannot remove an already published file."));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
            }
            Self::Saved(saved) => {
                ui.strong(tr("QOI saved"));
                receipt(ui, saved);
            }
            Self::Failed(e) => {
                if ui.button(tr("Review Again")).clicked() {
                    *act = Some(Act::ReviewAgain);
                }
                return Some(e.clone());
            }
        }
        if matches!(self, Self::Selected(_) | Self::Ready(..)) && ui.button(tr("Change Destination…")).clicked() && !blocked(app) {
            *self = Self::Choose;
            *act = Some(Act::ChoosePicture);
        }
        None
    }
}
