use super::{Scene, tr};
use effectcraft_engine::commands::plugin_review::scene::Surface;

fn field(ui: &mut egui::Ui, name: &str, value: egui::DragValue<'_>) -> bool {
    let label = ui.label(tr(name));
    ui.add(value).labelled_by(label.id).changed()
}

pub(super) fn controls(ui: &mut egui::Ui, scene: &mut Scene) -> Option<Result<(), String>> {
    let mut settings = scene.surface_settings()?.clone();
    let mut changed = false;
    let mut reset = false;
    ui.horizontal_wrapped(|ui| {
        let phase = match &mut settings {
            Surface::Lathe { segments, phase, .. } => {
                changed |= field(ui, "Segments", egui::DragValue::new(segments).range(3..=255));
                phase
            }
            Surface::WaveSheet { cells, phase, .. } | Surface::TwistedRibbon { cells, phase, .. } => {
                changed |= field(ui, "Columns", egui::DragValue::new(&mut cells[0]).range(1..=255));
                changed |= field(ui, "Rows", egui::DragValue::new(&mut cells[1]).range(1..=255));
                phase
            }
        };
        changed |= field(ui, "Phase (turns)", egui::DragValue::new(phase).range(-1.0..=1.0).speed(0.01));
    });
    if let Surface::Lathe { points, .. } = &mut settings {
        ui.label(tr("Profile · increasing heights from −1 to 1"));
        egui::ScrollArea::vertical().id_salt("lathe_points").max_height(150.).show(ui, |ui| {
            let mut edit = None;
            for i in 0..points.len() {
                ui.horizontal_wrapped(|ui| {
                    ui.label((i + 1).to_string());
                    let [r, h] = &mut points[i];
                    changed |= field(ui, "Radius", egui::DragValue::new(r).speed(0.001).range(0.01..=1.0));
                    changed |= field(ui, "Height", egui::DragValue::new(h).speed(0.001).range(-1.0..=1.0));
                    let mid = Surface::midpoint(points, i);
                    if ui.add_enabled(mid.is_some(), egui::Button::new(tr("Insert after"))).clicked() {
                        edit = Some((i, mid));
                    }
                    if ui.add_enabled(points.len() > 2, egui::Button::new(tr("Remove"))).clicked() {
                        edit = Some((i, None));
                    }
                });
            }
            if let Some((i, mid)) = edit {
                if let Some(point) = mid {
                    points.insert(i + 1, point);
                } else {
                    points.remove(i);
                }
                changed = true;
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        match &mut settings {
            Surface::Lathe { .. } => {}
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
