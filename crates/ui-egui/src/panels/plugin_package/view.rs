//! The preview canvas: drag Beacon's light or an author's X/Y control pair on the rendered frame,
//! compare the package with the original frame, and inspect other frames of the layer.
//!
//! A drag only moves the handle; the private preview re-renders once, on release. Handles are
//! placed through the frame the image shows, so a moved, scaled, rotated or 3D layer maps exactly.

use effectcraft_engine::commands::plugin_review::{Control, ControlPoint, FrameSpan, LayerLook, LightView, Settings};
use egui::{Color32, Pos2, Rect, Sense, Stroke, TextureHandle, Ui, pos2, vec2};

use super::{EffectcraftApp, PREVIEW_SIDE};
use crate::i18n::tr;
use crate::theme::Tokens;

/// What a drag on the preview does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tool {
    #[default]
    View,
    Compare,
    Light,
    Point(usize),
}

/// The image on screen and the frame it was rendered for.
pub(super) struct Shown {
    pub texture: TextureHandle,
    pub gpu_report: Option<String>,
    pub report: Vec<String>,
    pub comp: [f64; 2],
    /// The [`LayerLook::preview_frame`] the image was rendered for.
    pub key: Option<u32>,
    pub frame: Option<u32>,
    pub light: Option<LightView>,
}

/// Dialog-only state of the canvas. Nothing here reaches the project until Apply.
pub(super) struct Stage {
    pub tool: Tool,
    /// Width share of the original frame in Compare, from the left.
    split: f32,
    /// The handle under the pointer, in layer fractions, until release.
    drag: Option<[f64; 2]>,
    /// The frame under the slider while it is dragged.
    scrub: Option<u32>,
    pub span: Option<FrameSpan>,
    points: Vec<ControlPoint>,
    has_unplaced_points: bool,
    /// The package moves the light over time.
    animated: bool,
    /// Original frames rendered for this grant, by [`LayerLook::preview_frame`], oldest first
    /// and at most [`Stage::ORIGINALS`]: they depend only on the granted project and frame, so
    /// returning to a frame in Compare shows it again without a render.
    originals: Vec<(Option<u32>, TextureHandle)>,
    pub note: Option<String>,
}

impl Stage {
    pub fn new(settings: Settings, controls: &[Control], animated: bool, span: Option<FrameSpan>) -> Self {
        let beacon = matches!(settings, Settings::Beacon { .. });
        let points = Control::points(controls);
        Stage {
            tool: if beacon { Tool::Light } else { Tool::View },
            split: 0.5,
            drag: None,
            scrub: None,
            span,
            has_unplaced_points: !beacon && !points.is_empty(),
            points: if beacon { points } else { Vec::new() },
            animated,
            originals: Vec::new(),
            note: None,
        }
    }

    pub fn reset_controls(&mut self) {
        self.drag = None;
        self.scrub = None;
        self.note = None;
    }

    pub fn frame_key(&self, frame: Option<u32>) -> Option<u32> {
        frame.or_else(|| self.span.and_then(|span| span.enabled_at))
    }

    const ORIGINALS: usize = 8;

    /// The original frame the comparison needs and does not have.
    pub fn wants_original(&self, look: &LayerLook) -> bool {
        self.tool == Tool::Compare && self.original(look.preview_frame).is_none()
    }

    fn original(&self, key: Option<u32>) -> Option<&TextureHandle> {
        let key = self.frame_key(key);
        self.originals.iter().find(|(kept, _)| *kept == key).map(|(_, texture)| texture)
    }

    /// Keep the original frame rendered for `key`, letting go of the oldest beyond the limit.
    pub fn keep_original(&mut self, key: Option<u32>, texture: TextureHandle) {
        let key = self.frame_key(key);
        self.originals.retain(|(kept, _)| *kept != key);
        if self.originals.len() >= Self::ORIGINALS {
            drop(self.originals.remove(0));
        }
        self.originals.push((key, texture));
    }

    /// Choose what a drag does. Returns nothing: the choice alone renders nothing new.
    pub fn tools(&mut self, ui: &mut Ui, app: &mut EffectcraftApp, look: &LayerLook, controls: &[Control], t: &Tokens) {
        let beacon = matches!(look.settings, Settings::Beacon { .. });
        let visible = |p: &ControlPoint| [p.x, p.y].into_iter().all(|axis| Control::visible(controls, axis, &look.custom));
        if let Tool::Point(i) = self.tool
            && !self.points.get(i).is_some_and(visible)
        {
            self.tool = Tool::View;
            self.drag = None;
            self.note = None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(tr("On the preview")).color(t.text_dim));
            let mut tool = |ui: &mut Ui, app: &mut EffectcraftApp, id: &str, value: Tool, label: &str| {
                let r = ui.selectable_value(&mut self.tool, value, label);
                app.auto.add(&format!("dialog.pluginPackage.{id}"), r.rect, label);
                if r.changed() {
                    self.drag = None;
                    self.note = None;
                    ui.ctx().request_repaint();
                }
            };
            tool(ui, app, "viewOnly", Tool::View, tr("View"));
            tool(ui, app, "compare", Tool::Compare, tr("Compare with original"));
            if beacon {
                tool(ui, app, "lightHandle", Tool::Light, tr("Light Position"));
            }
            for (i, point) in self.points.iter().enumerate() {
                if !visible(point) {
                    continue;
                }
                tool(ui, app, &format!("point{i}"), Tool::Point(i), point.label.as_str());
            }
        });
        if self.has_unplaced_points {
            ui.label(egui::RichText::new(tr("This operation does not place its X/Y controls on the frame. Use the sliders below.")).color(t.text_dim));
        }
    }

    /// Frame inspection: any frame of the layer's visible span, rendered once the slider settles.
    /// Returns whether the requested frame changed.
    pub fn frames(&mut self, ui: &mut Ui, app: &mut EffectcraftApp, look: &mut LayerLook, t: &Tokens) -> bool {
        let Some(span) = self.span.filter(|s| s.count > 1) else { return false };
        let before = look.preview_frame;
        let pose = look.preview_pose;
        let mut on = before.is_some();
        let r = ui.checkbox(&mut on, tr("Inspect another frame"));
        app.auto.add("dialog.pluginPackage.inspectFrame", r.rect, "Inspect another frame");
        if r.changed() {
            look.preview_frame = on.then(|| span.enabled_at.unwrap_or(0));
            if on {
                look.preview_pose = None;
            }
            self.scrub = None;
        }
        if let Some(current) = look.preview_frame {
            let last = span.count - 1;
            ui.horizontal_wrapped(|ui| {
                let step = |ui: &mut Ui, app: &mut EffectcraftApp, id: &str, label: &str, enabled: bool| {
                    let r = ui.add_enabled(enabled, egui::Button::new(label));
                    app.auto.add(&format!("dialog.pluginPackage.{id}"), r.rect, label);
                    r.clicked()
                };
                if step(ui, app, "previousFrame", "◀", current > 0) {
                    look.preview_frame = Some(current - 1);
                }
                let mut value = self.scrub.unwrap_or(current);
                let first = span.first;
                let r = ui.add(egui::Slider::new(&mut value, 0..=last).custom_formatter(move |v, _| format!("{}", first + v as i64)).text(tr("Frame")));
                app.auto.add("dialog.pluginPackage.frame", r.rect, "Frame");
                if r.changed() {
                    self.scrub = Some(value);
                }
                if !r.dragged()
                    && let Some(settled) = self.scrub.take()
                {
                    look.preview_frame = Some(settled);
                }
                if step(ui, app, "nextFrame", "▶", current < last) {
                    look.preview_frame = Some(current + 1);
                }
            });
            ui.label(
                egui::RichText::new(tr("The playhead stays where you enabled. Release the slider to render the frame. Apply still writes the whole span."))
                    .color(t.text_dim),
            );
        }
        if look.preview_frame != before {
            self.note = None;
        }
        self.frame_key(look.preview_frame) != self.frame_key(before) || look.preview_pose != pose
    }

    /// Draw the preview and its handles. Returns whether `look` changed (on release only).
    pub fn canvas(&mut self, ui: &mut Ui, app: &mut EffectcraftApp, look: &mut LayerLook, shown: &Shown, live: bool, t: &Tokens) -> bool {
        let [w, h] = shown.texture.size().map(|v| v.max(1) as f32);
        let width = ui.available_width().min(PREVIEW_SIDE as f32 * w / h);
        let size = vec2(width, width * h / w);
        let current = self.frame_key(shown.key) == self.frame_key(look.preview_frame);
        if !live || !current {
            // Keep the layout steady while rendering, without presenting the previous
            // draft's pixels or accepting gestures against the wrong frame.
            self.drag = None;
            let (rect, _) = ui.allocate_exact_size(size, Sense::focusable_noninteractive());
            ui.painter().rect_filled(rect, 0., ui.visuals().faint_bg_color);
            return false;
        }
        let handle = match self.tool {
            Tool::Light => Some(look.light),
            Tool::Point(i) => self.points.get(i).and_then(|p| Some([f64::from(*look.custom.get(p.x)?), f64::from(*look.custom.get(p.y)?)])),
            Tool::View | Tool::Compare => None,
        };
        let interactive = ui.is_enabled() && (self.tool == Tool::Compare || (handle.is_some() && shown.light.is_some()));
        let (rect, response) = ui.allocate_exact_size(size, if interactive { Sense::click_and_drag() } else { Sense::hover() });
        let name = match (self.tool, handle) {
            (Tool::Compare, _) => tr("Preview, comparison divider").to_string(),
            (_, Some([x, y])) => format!("{} · X {:.0}% · Y {:.0}%", tr("Preview, drag to place"), x * 100.0, y * 100.0),
            _ => tr("Preview").to_string(),
        };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, interactive, &name));
        app.auto.add("dialog.pluginPackage.preview", rect, "Preview");
        let painter = ui.painter_at(rect);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(shown.texture.id(), rect, uv, Color32::WHITE);
        let mut changed = false;
        if self.tool == Tool::Compare {
            self.compare(ui, rect, &response, interactive, look, t);
        } else if let (Some(value), Some(view)) = (handle, shown.light) {
            let to_screen = |f: [f64; 2]| -> Option<Pos2> {
                let c = view.to_comp(f)?;
                Some(rect.min + vec2((c[0] / shown.comp[0]) as f32 * rect.width(), (c[1] / shown.comp[1]) as f32 * rect.height()))
            };
            if interactive {
                if let Some(p) = response.interact_pointer_pos()
                    && (response.is_pointer_button_down_on() || response.clicked() || response.drag_stopped())
                {
                    let comp = [f64::from((p.x - rect.left()) / rect.width()) * shown.comp[0], f64::from((p.y - rect.top()) / rect.height()) * shown.comp[1]];
                    if let Some(f) = view.to_fraction(comp) {
                        self.drag = Some(f);
                    }
                }
                if response.clicked() || response.drag_stopped() {
                    if let Some(f) = self.drag.take() {
                        changed = self.commit(look, f);
                    }
                } else if !ui.input(|i| i.pointer.any_down()) {
                    self.drag = None;
                }
                if response.has_focus() {
                    let nudge = ui.input(|i| {
                        let step = if i.modifiers.shift { 0.1 } else { 0.01 };
                        [
                            (egui::Key::ArrowLeft, [-step, 0.0]),
                            (egui::Key::ArrowRight, [step, 0.0]),
                            (egui::Key::ArrowUp, [0.0, -step]),
                            (egui::Key::ArrowDown, [0.0, step]),
                        ]
                        .into_iter()
                        .filter(|(key, _)| i.key_pressed(*key))
                        .fold([0.0, 0.0], |a, (_, d)| [a[0] + d[0], a[1] + d[1]])
                    });
                    if nudge != [0.0, 0.0] {
                        changed |= self.commit(look, [(value[0] + nudge[0]).clamp(0.0, 1.0), (value[1] + nudge[1]).clamp(0.0, 1.0)]);
                    }
                }
            }
            let at = self.drag.unwrap_or(value);
            if let Some(center) = to_screen(at).filter(|c| rect.expand(12.0).contains(*c)) {
                painter.circle_stroke(center, 9.0, Stroke::new(4.0, Color32::BLACK));
                painter.circle_stroke(center, 9.0, Stroke::new(2.0, Color32::WHITE));
                painter.circle_filled(center, 3.0, t.accent);
            }
            let caption = if self.drag.is_some() { tr("Release to render the preview") } else { tr("Drag or click to place. Arrow keys nudge.") };
            ui.label(egui::RichText::new(format!("X {:.1}%   Y {:.1}%   ·   {caption}", at[0] * 100.0, at[1] * 100.0)).color(t.text_dim));
            if self.animated && self.tool == Tool::Light {
                ui.label(egui::RichText::new(tr("The package animates the light: this handle offsets the whole path.")).color(t.text_dim));
            }
        } else if handle.is_some() {
            ui.label(egui::RichText::new(tr("Updating the preview before handles can be placed…")).color(t.text_dim));
        }
        if let Some(i) = shown.frame.and_then(|i| self.span.map(|s| s.first + i64::from(i))) {
            ui.label(egui::RichText::new(format!("{} {i}", tr("Frame"))).color(t.text_dim));
        }
        changed
    }

    fn commit(&mut self, look: &mut LayerLook, f: [f64; 2]) -> bool {
        match self.tool {
            Tool::Light if look.light != f => {
                look.light = f;
                true
            }
            Tool::Point(i) => {
                let Some(point) = self.points.get(i) else { return false };
                let mut changed = false;
                for (index, v) in [(point.x, f[0]), (point.y, f[1])] {
                    if let Some(slot) = look.custom.get_mut(index)
                        && *slot != v as f32
                    {
                        *slot = v as f32;
                        changed = true;
                    }
                }
                changed
            }
            _ => false,
        }
    }

    fn compare(&mut self, ui: &mut Ui, rect: Rect, response: &egui::Response, interactive: bool, look: &LayerLook, t: &Tokens) {
        let Some(original) = self.original(look.preview_frame).map(TextureHandle::id) else {
            if self.note.is_some() {
                return;
            }
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(egui::RichText::new(tr("Rendering the original frame…")).color(t.text_dim));
            });
            return;
        };
        if interactive && let Some(p) = response.interact_pointer_pos() {
            self.split = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        }
        if interactive && response.has_focus() {
            ui.input(|i| {
                if i.key_pressed(egui::Key::ArrowLeft) {
                    self.split = (self.split - 0.05).max(0.0);
                }
                if i.key_pressed(egui::Key::ArrowRight) {
                    self.split = (self.split + 0.05).min(1.0);
                }
            });
        }
        let x = rect.left() + rect.width() * self.split;
        let painter = ui.painter_at(rect);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.with_clip_rect(Rect::from_min_max(rect.min, pos2(x, rect.bottom())).intersect(painter.clip_rect())).image(original, rect, uv, Color32::WHITE);
        painter.vline(x, rect.y_range(), Stroke::new(1.5, Color32::WHITE));
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(tr("Left: original. Right: with the package.")).color(t.text_dim));
            for (label, split) in [("Original", 1.0), ("Split", 0.5), ("Package", 0.0)] {
                if ui.button(tr(label)).clicked() {
                    self.split = split;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resetting_controls_keeps_originals_and_only_aliases_exact_frame_times() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture("original", egui::ColorImage::filled([1, 1], Color32::WHITE), egui::TextureOptions::LINEAR);
        let settings = Settings::Grade { contrast: 1.0, saturation: 1.0, strength: 1.0 };
        for enabled_at in [None, Some(3)] {
            let mut stage = Stage::new(settings, &[], false, Some(FrameSpan { first: 8, count: 10, enabled_at }));
            stage.keep_original(None, texture.clone());
            stage.reset_controls();
            assert_eq!(stage.original(None).map(TextureHandle::id), Some(texture.id()));
            assert_eq!(stage.original(Some(3)).is_some(), enabled_at.is_some());
            assert!(stage.original(Some(4)).is_none());
        }
    }
}
