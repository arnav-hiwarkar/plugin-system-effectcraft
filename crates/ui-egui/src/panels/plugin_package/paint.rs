use crate::i18n::tr;
use effectcraft_engine::commands::plugin_review::{BrushBoard, LayerLook, MAX_POINTS, StrokePoint};
use egui::{Color32, Pos2, Rect, Sense, TextureHandle, Ui, pos2, vec2};

pub(super) struct Paint {
    board: BrushBoard,
    texture: Option<TextureHandle>,
    tool: Option<usize>,
    stroke: Vec<StrokePoint>,
    error: Option<String>,
}

impl Paint {
    pub(super) fn new(board: BrushBoard) -> Self {
        Self { board, texture: None, tool: None, stroke: Vec::new(), error: None }
    }

    pub(super) fn reset(&mut self, look: &mut LayerLook) {
        self.board.clear(look);
        self.stroke.clear();
        self.texture = None;
        self.error = None;
    }

    pub(super) fn ready(&self) -> bool {
        self.stroke.is_empty() && self.error.is_none()
    }

    fn point(&mut self, rect: Rect, pos: Pos2) {
        let ([w, h], _) = self.board.plane();
        let relative = (pos - rect.min) / rect.size();
        let x = relative.x.clamp(0.0, 1.0) * w as f32;
        let y = relative.y.clamp(0.0, 1.0) * h as f32;
        if self.stroke.last().is_some_and(|p| (p.x - x).powi(2) + (p.y - y).powi(2) < 0.25) {
            return;
        }
        if self.stroke.len() == MAX_POINTS {
            self.stroke.clear();
            self.error = Some(tr("Stroke too long. Use shorter strokes.").to_string());
            return;
        }
        self.stroke.push(StrokePoint { x, y, pressure: 1.0 });
    }

    fn pad(&mut self, ui: &mut Ui, look: &mut LayerLook, tool: usize) -> bool {
        let ([w, h], pixels) = self.board.plane();
        let tex = self.texture.get_or_insert_with(|| {
            let image = egui::ColorImage::from_gray([w, h], pixels);
            ui.ctx().load_texture("plugin-holdout", image, egui::TextureOptions::LINEAR)
        });
        let size = vec2(w as f32, h as f32);
        let scale = (ui.available_width() / size.x).min(320.0 / size.max_elem());
        let response = ui.add(egui::Image::new((tex.id(), size * scale)).sense(Sense::click_and_drag()));
        let rect = response.rect;
        let painter = ui.painter_at(rect);
        let border = egui::Stroke::new(1.0, Color32::from_white_alpha(50));
        for n in 1..4 {
            let t = n as f32 / 4.0;
            let (x, y) = (rect.left() + t * rect.width(), rect.top() + t * rect.height());
            painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], border);
            painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], border);
        }
        if !ui.is_enabled() || !ui.input(|i| i.focused) {
            self.stroke.clear();
            return false;
        }
        if response.drag_started() || response.clicked() {
            self.stroke.clear();
            self.error = None;
            if let Some(origin) = ui.input(|i| i.pointer.press_origin()).or_else(|| response.interact_pointer_pos()) {
                self.point(rect, origin);
            }
        }
        if !self.stroke.is_empty()
            && let Some(pos) = response.interact_pointer_pos()
        {
            self.point(rect, pos);
        }
        if !self.stroke.is_empty() && (response.drag_stopped() || response.clicked()) {
            let result = self.board.paint(look, tool, &self.stroke);
            self.stroke.clear();
            match result {
                Ok(()) => return true,
                Err(e) => self.error = Some(e),
            }
        }
        if !ui.input(|i| i.pointer.any_down()) {
            self.stroke.clear();
        }
        let screen = |p: &StrokePoint| rect.min + vec2(p.x, p.y) * scale;
        for pair in self.stroke.windows(2) {
            painter.line_segment([screen(&pair[0]), screen(&pair[1])], egui::Stroke::new(2.0, Color32::LIGHT_BLUE));
        }
        false
    }

    pub(super) fn show(&mut self, ui: &mut Ui, look: &mut LayerLook) -> bool {
        ui.separator();
        ui.strong(tr("Light holdout"));
        ui.weak(tr("Paint on the layer grid. White blocks the light. Release to refresh the composition."));
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            for (i, name) in self.board.names().enumerate() {
                if ui.selectable_label(self.tool == Some(i), name).clicked() {
                    self.tool = Some(i);
                    self.stroke.clear();
                    self.error = None;
                }
            }
            if ui.add_enabled(self.board.can_undo(), egui::Button::new(tr("Undo stroke"))).clicked() {
                self.board.undo(look);
                self.error = None;
                changed = true;
            }
            if ui.button(tr("Clear holdout")).clicked() {
                self.reset(look);
                changed = true;
            }
        });
        if let Some(tool) = self.tool {
            changed |= self.pad(ui, look, tool);
        } else {
            ui.label(tr("Choose a brush to paint, or leave the light unmasked."));
        }
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, e.as_str());
            if ui.button(tr("Discard failed stroke")).clicked() {
                self.error = None;
            }
        }
        if changed {
            self.texture = None;
            ui.ctx().request_repaint();
        }
        changed
    }
}
