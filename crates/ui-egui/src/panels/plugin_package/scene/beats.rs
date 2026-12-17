use super::tr;
use effectcraft_engine::commands::plugin_review::scene::{BeatEdit, BeatOptions, BeatSpeed};

#[derive(Default)]
pub(super) struct Controls {
    pub options: BeatOptions,
    number: usize,
    sample: u64,
}

impl Controls {
    pub fn show(&mut self, ui: &mut egui::Ui) -> bool {
        let o = &mut self.options;
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            let speed = o.speed;
            ui.radio_value(&mut o.speed, BeatSpeed::Half, tr("Half time"));
            ui.radio_value(&mut o.speed, BeatSpeed::Detected, tr("Detected tempo"));
            ui.radio_value(&mut o.speed, BeatSpeed::Double, tr("Double time"));
            let phase = ui.label(tr("Phase in samples"));
            let shift = ui.add(egui::DragValue::new(&mut o.phase_samples).range(-8_388_608..=8_388_608)).labelled_by(phase.id);
            changed = speed != o.speed || shift.changed();
            if changed {
                o.edits.clear();
            }
        });
        ui.label(tr("Changing tempo or phase clears corrections. Use beat numbers starting at 1 and absolute WAV samples starting at 0."));
        ui.horizontal_wrapped(|ui| {
            self.number = self.number.max(1);
            let number = ui.label(tr("Beat number"));
            ui.add(egui::DragValue::new(&mut self.number).range(1..=513)).labelled_by(number.id);
            let sample = ui.label(tr("WAV sample"));
            ui.add(egui::DragValue::new(&mut self.sample).range(0..=8_388_607)).labelled_by(sample.id);
            ui.add_enabled_ui(o.edits.len() < 512, |ui| {
                for (label, edit) in [
                    ("Move beat", BeatEdit::Move(self.number, self.sample)),
                    ("Insert before", BeatEdit::Insert(self.number, self.sample)),
                    ("Remove beat", BeatEdit::Remove(self.number)),
                ] {
                    if ui.button(tr(label)).clicked() {
                        o.edits.push(edit);
                        changed = true;
                    }
                }
            });
            if !o.edits.is_empty() && ui.button(tr("Undo correction")).clicked() {
                o.edits.pop();
                changed = true;
            }
        });
        if !o.edits.is_empty() {
            ui.label(format!("{} · {}", tr("Pending corrections"), o.edits.len()));
        }
        changed
    }
}
