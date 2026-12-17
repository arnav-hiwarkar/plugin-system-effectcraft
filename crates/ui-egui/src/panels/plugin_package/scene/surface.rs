use super::{Scene, tr};
use effectcraft_engine::commands::plugin_review::scene::Surface;

fn field(ui: &mut egui::Ui, name: &str, value: egui::DragValue<'_>) -> bool {
    let label = ui.label(tr(name));
    ui.add(value).labelled_by(label.id).changed()
}

pub(super) fn controls(ui: &mut egui::Ui, scene: &mut Scene) -> Option<Result<(), String>> {
    let mut settings = scene.surface_settings()?.clone();
    let (cells, phase) = match &mut settings {
        Surface::WaveSheet { cells, phase, .. } | Surface::TwistedRibbon { cells, phase, .. } => (cells, phase),
    };
    let mut changed = false;
    let mut reset = false;
    ui.horizontal_wrapped(|ui| {
        changed |= field(ui, "Columns", egui::DragValue::new(&mut cells[0]).range(1..=255));
        changed |= field(ui, "Rows", egui::DragValue::new(&mut cells[1]).range(1..=255));
        changed |= field(ui, "Phase (turns)", egui::DragValue::new(phase).range(-1.0..=1.0).speed(0.01));
    });
    ui.horizontal_wrapped(|ui| {
        match &mut settings {
            Surface::WaveSheet { cycles, amplitude, .. } => {
                changed |= field(ui, "Cycles U", egui::DragValue::new(&mut cycles[0]).range(0..=63));
                changed |= field(ui, "Cycles V", egui::DragValue::new(&mut cycles[1]).range(0..=63));
                changed |= field(ui, "Amplitude", egui::DragValue::new(amplitude).range(0.0..=0.5).speed(0.01));
            }
            Surface::TwistedRibbon { width, twist, .. } => {
                changed |= field(ui, "Width", egui::DragValue::new(width).range(0.01..=1.0).speed(0.01));
                changed |= field(ui, "Twist (turns)", egui::DragValue::new(twist).range(-8.0..=8.0).speed(0.01));
            }
        }
        reset = ui.button(tr("Reset to Package Defaults")).clicked();
    });
    (changed || reset).then(|| scene.configure_surface((!reset).then_some(settings)))
}
