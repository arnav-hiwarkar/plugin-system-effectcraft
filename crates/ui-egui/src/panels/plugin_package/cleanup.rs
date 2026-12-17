use super::{Act, EffectcraftApp, blocked, tr};
use effectcraft_engine::{
    commands::plugin_review::cleanup::{Cleanup, Page},
    project::Marker,
};

pub(crate) struct Dialog {
    title: String,
    review: Result<Cleanup, String>,
    cursor: usize,
}

impl Dialog {
    pub(super) fn new(title: String, review: Result<Cleanup, String>) -> Self {
        Self { title, review, cursor: 0 }
    }

    pub(super) fn confirm(self, app: &mut EffectcraftApp) -> Result<(), String> {
        self.review?.confirm(&mut app.session)
    }

    pub(super) fn show(&mut self, app: &mut EffectcraftApp, ui: &mut egui::Ui, act: &mut Option<Act>) -> Option<String> {
        if blocked(app) {
            return None;
        }
        ui.strong(&self.title);
        ui.separator();
        if let Ok(review) = &mut self.review {
            let result = match review.page(&app.session, self.cursor) {
                Ok(Page::Consent { composition, prefix }) => {
                    ui.strong(format!("{} #{composition}", tr("Active composition")));
                    ui.label(format!("{} {prefix:?}", tr("Literal comment prefix")));
                    ui.label(tr("Check composition markers and project dependencies privately. No marker is selected. Only confirmation removes a marker."));
                    if ui.button(tr("Enable Marker Review")).clicked() {
                        review.enable(&app.session)
                    } else {
                        return None;
                    }
                }
                Ok(Page::Browse { count, number, marker }) => {
                    ui.label(format!("{} {} / {count}", tr("Eligible marker"), self.cursor + 1));
                    details(ui, number, marker);
                    let displayed = self.cursor;
                    ui.horizontal(|ui| {
                        if ui.add_enabled(self.cursor > 0, egui::Button::new(tr("Previous"))).clicked() {
                            self.cursor -= 1;
                        } else if ui.add_enabled(self.cursor + 1 < count, egui::Button::new(tr("Next"))).clicked() {
                            self.cursor += 1;
                        }
                    });
                    if ui.button(tr("Choose This Marker")).clicked() && displayed == self.cursor {
                        review.select(&app.session, self.cursor)
                    } else {
                        return None;
                    }
                }
                Ok(Page::Preview { number, marker }) => {
                    ui.strong(tr("Remove this composition marker?"));
                    details(ui, number, marker);
                    ui.label(tr("Only this point marker will be removed. Undo restores it."));
                    ui.push_id("confirm_marker", |ui| {
                        if ui.button(tr("Confirm Removal")).clicked() {
                            *act = Some(Act::ConfirmRemoval);
                        } else if ui.button(tr("Review Again")).clicked() {
                            *act = Some(Act::ReviewAgain);
                        }
                    });
                    return None;
                }
                Err(error) => Err(error),
            };
            if let Err(error) = result {
                self.review = Err(error);
            }
            ui.ctx().request_repaint();
        }
        if let Err(error) = &self.review {
            if ui.button(tr("Review Again")).clicked() {
                *act = Some(Act::ReviewAgain);
            }
            return Some(tr(error).to_owned());
        }
        None
    }
}

fn details(ui: &mut egui::Ui, number: usize, marker: &Marker) {
    ui.label(format!("{} #{number}", tr("Composition marker")));
    ui.label(format!("{} {:?}", tr("Comment"), marker.comment));
    ui.label(format!("{} {:.6} s · {} {}", tr("Composition time"), marker.time.seconds(), marker.time.0, tr("ticks")));
}
