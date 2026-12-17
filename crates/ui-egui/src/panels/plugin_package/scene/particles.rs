use super::tr;
use effectcraft_engine::commands::plugin_review::scene::{ParticleMotion, Preview, Scene};

#[derive(Default)]
pub(super) struct Controls {
    pub motion: Option<ParticleMotion>,
    events: Vec<usize>,
}

impl Controls {
    pub fn edit(&mut self, ui: &mut egui::Ui, defaults: ParticleMotion) -> bool {
        let motion = self.motion.get_or_insert(defaults);
        let before = *motion;
        ui.horizontal_wrapped(|ui| {
            let seed = ui.label(tr("Seed"));
            ui.add(egui::DragValue::new(&mut motion.seed)).labelled_by(seed.id);
            for (label, value) in ["Wind X", "Gravity Y"].into_iter().zip(&mut motion.acceleration) {
                let name = ui.label(tr(label));
                ui.add(egui::DragValue::new(value).range(-8.0..=8.0).speed(0.01)).labelled_by(name.id);
            }
            let drag = ui.label(tr("Drag"));
            ui.add(egui::DragValue::new(&mut motion.drag).range(0.0..=20.0).speed(0.01)).labelled_by(drag.id);
            if ui.button(tr("Reset motion")).clicked() {
                *motion = defaults;
            }
        });
        *motion != before
    }

    pub fn index_bake(&mut self, scene: &Scene, preview: &Preview, bounds: egui::Rect) -> usize {
        self.events = scene.particle_event_ticks(preview);
        // A sparse emitter can be entirely empty at the midpoint. Prefer
        // visible centers, breaking ties toward the middle of the animation.
        let frames = preview.frames();
        frames
            .iter()
            .enumerate()
            .max_by_key(|(i, frame)| {
                let visible = frame.particles.iter().filter(|([x, y], _, _)| bounds.contains(egui::pos2(*x as f32, *y as f32))).count();
                (visible, frame.particles.len(), std::cmp::Reverse(i.abs_diff(frames.len() / 2)))
            })
            .map_or(0, |(i, _)| i)
    }

    fn neighbors(&self, tick: usize) -> (Option<usize>, Option<usize>) {
        let before = self.events.partition_point(|&t| t < tick);
        let after = self.events.partition_point(|&t| t <= tick);
        (before.checked_sub(1).and_then(|i| self.events.get(i)).copied(), self.events.get(after).copied())
    }

    pub fn seek(&self, ui: &mut egui::Ui, tick: &mut usize, last: usize) {
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::Slider::new(tick, 0..=last).text(tr("Tick")));
            let (prev, next) = self.neighbors(*tick);
            for (label, dest) in [("Start", Some(0)), ("Previous event", prev), ("Next event", next)] {
                if ui.add_enabled(dest.is_some(), egui::Button::new(tr(label))).clicked()
                    && let Some(at) = dest
                {
                    *tick = at;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_skips_current_marker_and_stops_at_both_ends() {
        let c = Controls { events: vec![0, 60, 120], ..Default::default() };
        assert_eq!(c.neighbors(0), (None, Some(60)));
        assert_eq!(c.neighbors(59), (Some(0), Some(60)));
        assert_eq!(c.neighbors(60), (Some(0), Some(120)));
        assert_eq!(c.neighbors(120), (Some(60), None));
    }
}
