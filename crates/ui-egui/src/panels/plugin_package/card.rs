use super::{Act, EffectcraftApp, blocked, tr};
use effectcraft_engine::commands::plugin_review::{
    PreviewTask,
    card::{CardOffer, Instance, Permission, Preview, Values},
};

pub(crate) struct Dialog {
    offer: CardOffer,
    instance: Result<Instance, String>,
    headline: Option<u64>,
    badge: Option<u64>,
    values: Values,
    permission: Option<Permission>,
    pending: Option<PreviewTask<Preview>>,
    shown: Option<(Preview, egui::TextureHandle)>,
    error: Option<String>,
}

impl Drop for Dialog {
    fn drop(&mut self) {
        if let Some(permission) = &self.permission {
            permission.cancel()
        }
    }
}

impl Dialog {
    pub(super) fn new(offer: CardOffer, instance: Result<Instance, String>) -> Self {
        let values = offer.card.defaults();
        Self { offer, instance, headline: None, badge: None, values, permission: None, pending: None, shown: None, error: None }
    }

    pub(super) fn show(&mut self, app: &mut EffectcraftApp, ui: &mut egui::Ui, act: &mut Option<Act>) -> Option<String> {
        let card = &self.offer.card;
        let [a, b, c] = card.version;
        ui.strong(format!("{} · {} · {a}.{b}.{c}", card.title, card.id));
        ui.label(format!("{} · {}", tr("Digest"), self.offer.status.digest));
        if let Ok(instance) = &self.instance {
            let live = app.session.plugin_review.card_offer().is_ok_and(|offer| offer.status.digest == self.offer.status.digest);
            let stale = if !live || (self.permission.is_none() && !app.session.card_target_matches(instance)) {
                Some(tr("The package or selection changed. Review again.").to_string())
            } else {
                self.permission.as_ref().and_then(|permission| app.session.check_card_instance(permission).err())
            };
            if let Some(error) = stale {
                if let Some(permission) = self.permission.take() {
                    permission.cancel()
                }
                self.pending = None;
                self.shown = None;
                self.headline = None;
                self.badge = None;
                self.values = card.defaults();
                self.instance = Err(error);
            }
        }
        let instance = match &self.instance {
            Ok(instance) => instance,
            Err(error) => {
                if ui.button(tr("Review Again")).clicked() {
                    *act = Some(Act::ReviewAgain)
                }
                return Some(error.clone());
            }
        };
        ui.strong(&instance.label);
        ui.label(tr(if self.permission.is_some() { "Enabled for this instance" } else { "Off" }));
        ui.label(tr("Allow a private frame preview and two instance overrides. Mirrors follow the original. The source stays unchanged."));
        ui.add_enabled_ui(self.permission.is_none(), |ui| {
            for (role, label, choices, selection) in [
                (&card.headline.id, &card.headline.label, &instance.headlines, &mut self.headline),
                (&card.badge.id, &card.badge.label, &instance.badges, &mut self.badge),
            ] {
                ui.strong(format!("{label} · {role}"));
                for dest in choices {
                    let r = ui.radio_value(selection, Some(dest.id), dest.label.as_str());
                    app.auto.add(&format!("dialog.pluginPackage.card.{role}.{}", dest.id), r.rect, &dest.label);
                }
            }
        });
        if self.permission.is_none() {
            let enable = ui.add_enabled(self.headline.is_some() && self.badge.is_some(), egui::Button::new(tr("Enable for This Instance")));
            app.auto.add("dialog.pluginPackage.card.enable", enable.rect, "Enable for This Instance");
            if enable.clicked()
                && !blocked(app)
                && let (Some(headline), Some(badge)) = (self.headline, self.badge)
            {
                match app.session.enable_card_instance(&self.offer, instance, headline, badge) {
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
        let permission = self.permission.as_ref()?;
        let label = ui.label(format!("{} · {} · {}/{} bytes", card.headline.label, tr("Single line"), self.values.headline.len(), card.headline.max_bytes));
        let text = ui.text_edit_singleline(&mut self.values.headline).labelled_by(label.id);
        let badge = ui.checkbox(&mut self.values.badge, card.badge.label.as_str());
        app.auto.add("dialog.pluginPackage.card.headline", text.rect, &card.headline.label);
        app.auto.add("dialog.pluginPackage.card.badge", badge.rect, &card.badge.label);
        if text.changed() || badge.changed() {
            self.pending = None;
            self.shown = None;
            self.error = None;
        }
        if let Some(result) = self.pending.as_ref().and_then(PreviewTask::poll) {
            self.pending = None;
            match result {
                Ok(mut preview) => {
                    let pixels = egui::ColorImage::from_rgba_premultiplied(preview.size, &preview.pixels);
                    preview.pixels = vec![];
                    let texture = ui.ctx().load_texture("card-instance", pixels, egui::TextureOptions::LINEAR);
                    self.shown = Some((preview, texture));
                }
                Err(e) => self.error = Some(e),
            }
        }
        let preview = ui.add_enabled(self.pending.is_none(), egui::Button::new(tr("Preview Instance")));
        app.auto.add("dialog.pluginPackage.card.preview", preview.rect, "Preview Instance");
        if preview.clicked() && !blocked(app) {
            self.shown = None;
            self.error = None;
            let ctx = ui.ctx().clone();
            match app.session.preview_card_instance(permission, &self.values, move || ctx.request_repaint()) {
                Ok(task) => self.pending = Some(task),
                Err(e) => self.error = Some(e),
            }
        }
        if self.pending.is_some() {
            ui.label(tr("Rendering preview…"));
        }
        if let Some((_, texture)) = &self.shown {
            ui.image(texture);
            let apply = ui.button(tr("Apply to This Instance"));
            app.auto.add("dialog.pluginPackage.card.apply", apply.rect, "Apply to This Instance");
            if apply.clicked() && !blocked(app) {
                *act = Some(Act::Apply)
            }
        }
        self.error.clone()
    }

    pub(super) fn apply(&mut self, app: &mut EffectcraftApp) -> Result<(), String> {
        let permission = self.permission.take().ok_or("Enable the instance first.")?;
        let (preview, _) = self.shown.take().ok_or("Preview the instance first.")?;
        app.session.apply_card_instance(permission, preview)
    }
}
