use super::{Act, EffectcraftApp, blocked, tr};
use effectcraft_engine::commands::plugin_review::inspection::{Inspection, Page};

pub(crate) struct Dialog {
    title: String,
    review: Result<Inspection, String>,
    cursor: usize,
}

impl Dialog {
    pub(super) fn new(title: String, review: Result<Inspection, String>) -> Self {
        Self { title, review, cursor: 0 }
    }

    pub(super) fn show(&mut self, app: &mut EffectcraftApp, ui: &mut egui::Ui, act: &mut Option<Act>) -> Option<String> {
        ui.strong(&self.title);
        ui.separator();
        if let Ok(review) = &mut self.review {
            ui.strong(format!("{} #{}", tr("Active composition"), review.composition()));
            ui.label(tr("Inspect reads the layer count, names, visibility and lock switches, and canvas dimensions once. Nested compositions stay closed."));
            ui.weak(tr("Private to this dialog. No media, paths, thumbnails, monitoring, edits or saved report."));
            ui.add_space(10.0);
            match review.page(&app.session, self.cursor) {
                Ok(None) => {
                    let checks = review.checks();
                    ui.label(checks.iter().map(|check| tr(check)).collect::<Vec<_>>().join(" · "));
                    let inspect = ui.button(tr("Inspect"));
                    app.auto.add("dialog.pluginPackage.inspect", inspect.rect, "Inspect");
                    if !inspect.clicked() || blocked(app) {
                        return None;
                    }
                    match review.inspect(&app.session) {
                        Ok(()) => {
                            ui.ctx().request_repaint();
                            return None;
                        }
                        Err(error) => self.review = Err(error),
                    }
                }
                Ok(Some(page)) => {
                    results(app, ui, page, &mut self.cursor);
                    return None;
                }
                // Drop the private report permanently on the first stale frame.
                Err(error) => self.review = Err(error),
            }
        }
        let again = ui.button(tr("Review Again"));
        app.auto.add("dialog.pluginPackage.review", again.rect, "Review Again");
        if again.clicked() {
            *act = Some(Act::ReviewAgain);
        }
        self.review.as_ref().err().cloned()
    }
}

fn results(app: &mut EffectcraftApp, ui: &mut egui::Ui, page: Page<'_>, cursor: &mut usize) {
    ui.strong(format!("{} {}   ·   {} {}", tr("Layers checked"), page.checked, tr("Findings"), page.count));
    let Some(issue) = page.issue else {
        ui.label(tr("No issues found by this package."));
        return;
    };
    ui.group(|ui| {
        ui.set_min_width(ui.available_width());
        if let Some((number, name)) = page.layer {
            // A single valid name can occupy the entire byte budget. Keep text
            // shaping bounded and make any display abbreviation explicit.
            let mut chars = name.chars();
            let mut label: String = chars.by_ref().take(120).map(|c| if c.is_control() { ' ' } else { c }).collect();
            if chars.next().is_some() {
                label.push('…');
            }
            if label.trim().is_empty() {
                label = tr("(unnamed)").to_owned();
            }
            ui.strong(format!("{} {number} · {label}", tr("Layer")));
        } else {
            ui.strong(tr("Composition"));
        }
        ui.label(tr(issue));
    });
    ui.horizontal_wrapped(|ui| {
        let previous = ui.add_enabled(*cursor > 0, egui::Button::new(tr("Previous")));
        app.auto.add("dialog.pluginPackage.inspect.previous", previous.rect, "Previous");
        ui.label(format!("{} / {}", *cursor + 1, page.count));
        let next = ui.add_enabled(*cursor + 1 < page.count, egui::Button::new(tr("Next")));
        app.auto.add("dialog.pluginPackage.inspect.next", next.rect, "Next");
        if previous.clicked() {
            *cursor -= 1;
        } else if next.clicked() {
            *cursor += 1;
        }
    });
}
